// The iPhone app's display fixture (P5D.4): what the page computes only to show
// (hand names, bet sizes and button labels, the hand log's lines, the pots'
// lines, seat words, faces, replay steps and card names), written from the
// TypeScript for RiverMindKit's tests to match exactly (DisplayParityTests.swift).
// The cases are seeded: random card sets for every class of hand, and hands the
// engine plays from random stacks, read back as `HandDetail`s as a viewer gets
// them, so the replay sees every kind of step and pot.
//
// This test fails while the committed fixture is stale. `pnpm ios:fixtures`
// writes it again. A change to either side lands in both in the same commit.
import { readFileSync, writeFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { evaluate } from '../../engine/evaluator.ts';
import {
	callLabel,
	clampAmount,
	describeEvent,
	potFraction,
	potLines,
	presets,
	raiseLabel
} from '../../nl/bet.ts';
import {
	avatarClass,
	botLabel,
	championLine,
	chipFor,
	personAvatar,
	podName,
	seatLabel,
	seatStatus,
	seatsNote,
	winRate
} from '../../nl/faces.ts';
import { HAND_CLASSES, nameHand } from '../../nl/hand-name.ts';
import { betSpot, clockLeft, placeOf, places, sideOf, type Shape } from '../../nl/layout.ts';
import {
	affordableBuyIns,
	botNote,
	botsFor,
	BUY_INS,
	buyInLabel,
	FRIEND_NOTE,
	hasRoom,
	INVITE_CLOSED_NOTE,
	inviteLine,
	inviteLink,
	inviteShort,
	pips,
	PLAY_NOW_NOTE,
	PRACTICE_SETUP_NOTE,
	practiceBots,
	practiceNote,
	PRIVATE_NOTE,
	SETUP_NOTE,
	seatsText,
	tableChoice,
	tableDetail,
	trainedNote,
	WALLET_HINT
} from '../../nl/lobby.ts';
import { buildReplay, describeAction, shortCard, stageOf, stepForKey } from '../../nl/replay.ts';
import { REACTIONS, REPORT_REASONS, VOICE_REPORT_NOTE, relationText } from '../../nl/safety.ts';
import {
	BITRATE_TEXT,
	LEVEL_SEGMENTS,
	QUALITY_TEXT,
	SEAT_VOICE_TEXT,
	VOICE_ABOUT,
	VOICE_CODE_HINT,
	VOICE_RECONNECTING,
	VOICE_STRANGERS,
	litSegments,
	seatVoiceText,
	silencedText
} from '../../nl/voice-words.ts';
import {
	BOT_CAVEATS,
	BOT_RULES,
	BOTS_LEAD,
	CONDUCT,
	EASY_MEDIUM_REPORT_PATH,
	HARD_ADAPTATION_ABOUT,
	HARD_ADAPTATION_REPORT_PATH,
	LIFELIKE_ABOUT,
	LIFELIKE_REPORT_PATH,
	measuredText,
	REPOSITORY,
	SIMPLE_BOTS,
	TABLE_RULES
} from '../../nl/content.ts';
import {
	COACH_BOT_HEADING,
	COACH_DISCLAIMER,
	COACH_PRACTICE_ONLY,
	COACH_REPLAY_BUTTON,
	COACH_REPLAY_LIFELIKE_BUTTON,
	COACH_SETUP_NOTE,
	COACH_TITLE,
	DRILLS,
	EMPTY_COACH_STATS,
	RATING_LABELS,
	coachStatsLine,
	formatProb,
	recordCoachRating
} from '../../nl/coach.ts';
import { NO_STATS, practiceLine, STATS_NOTE, STATS_TITLE, statLines } from '../../nl/stats.ts';
import * as analyticsWords from '../../nl/analytics.ts';
import * as friendWords from '../../nl/friends.ts';
import { analyticsOf, type AnalyticsHand } from './analytics.ts';
import { POSITIONS, statsFromGroups } from './stats.ts';
import {
	PRE_ACTIONS,
	PRE_ACTION_HINT,
	PRE_ACTION_TEXT,
	offersPreActions,
	preActionMove
} from '../../nl/preaction.ts';
import { AUTO_MUCK_HINT, SPEEDS, SPEED_HINT, SPEED_TEXT } from '../../nl/preferences.ts';
import { SHORTCUTS } from '../../nl/shortcuts.ts';
import {
	buyInHint,
	busted,
	canMuckCards,
	canShowCards,
	dealtIn,
	dockLine,
	emptySeat,
	EMPTY_SEAT_TEXT,
	handLine,
	hasSeatRoom,
	inHand,
	joinLine,
	logLines,
	spokenEvent,
	turnText,
	myTurn,
	nameOf,
	noHandText,
	pendingRebuyText,
	rebuyRoom,
	refillText,
	reviewable,
	runoutBoards,
	runoutLog,
	runoutView,
	waitingFor
} from '../../nl/table.ts';
import { boardBeforeRunout, RUNOUT_BEAT, runoutSteps } from '../../engine/runout.ts';
import type * as p from '../../protocol-v2.ts';
import { cardName } from '../../wording.ts';
import {
	choice,
	randint,
	randomAction,
	randomConfig,
	randomStacks,
	uniform
} from '../engine/fuzz.ts';
import { handRecord } from '../engine/history.ts';
import { type Random } from '../engine/random.ts';
import { seededRandom } from '../engine/random.testing.ts';
import {
	apply,
	isOver,
	legalActions,
	potTotal,
	startHand,
	type HandState
} from '../engine/state.ts';
import type { PlayedHand } from './hands.ts';
import { handDetail } from './views.ts';

const FIXTURE = new URL('../../../../../ios/RiverMindKit/Fixtures/display.json', import.meta.url);
const PROTOCOL = new URL('../../../../../ios/RiverMindKit/Fixtures/protocol.json', import.meta.url);

const SUITS: p.Suit[] = ['clubs', 'diamonds', 'hearts', 'spades'];
/** The engine's card number, rank * 4 + suit with clubs, diamonds, hearts, spades. */
const engineCard = (card: p.Card) => (card.rank - 2) * 4 + SUITS.indexOf(card.suit);
const protocolCard = (n: number): p.Card => ({ rank: (n >> 2) + 2, suit: SUITS[n & 3] });
const DECK: p.Card[] = Array.from({ length: 52 }, (_, n) => protocolCard(n));

function shuffled(rng: Random): p.Card[] {
	const deck = [...DECK];
	for (let i = deck.length - 1; i > 0; i--) {
		const j = rng.below(i + 1);
		[deck[i], deck[j]] = [deck[j], deck[i]];
	}
	return deck;
}

const parse = (text: string) =>
	text.split(' ').map((c): p.Card => {
		const rank = '23456789TJQKA'.indexOf(c[0]) + 2;
		return { rank, suit: SUITS['cdhs'.indexOf(c[1])] };
	});

// ---- Hand names, with the evaluator's value for five to seven cards.

/** Hands a random deal rarely makes, and the words with a rule of their own. */
const NAMED = [
	'As Ks Qs Js Ts',
	'Ah Kh Qh Jh Th 9h 2c',
	'5d 4d 3d 2d Ad',
	'5d 4d 3d 2d Ad 6d Kc',
	'9c 8c 7c 6c 5c 4c 3c',
	'8s 7s 6s 5s 4s',
	'Ac 2d 3h 4s 5c',
	'Ac 2d 3h 4s 5c 6d',
	'Ac Kd Qh Js Tc',
	'Ac Kd Qh Js Tc 9d 8h',
	'6c 6d 6h 6s 2c',
	'6c 6d 6h 6s Ac Ad Ah',
	'Ac Ad Ah Kc Kd Kh 2s',
	'8c 8d 8h 6c 6d 6h 6s',
	'8c 8d 8h 7c 7d 2s 2h',
	'6c 6d 2h 2s 9c 9d 4h',
	'Ac Kc 9c 7c 3c 2c 4d',
	'8c 6c 5c 4c 2c',
	'Ac Ad',
	'7c 2d',
	'8h 8d',
	'Ac Ad Kc',
	'Ac Kd Qh Js',
	'5c 4d 3h 2s',
	'Tc Td Th',
	'Tc 9d 8h 7s 6c 5d'
];

function handCases(rng: Random) {
	const cases: { cards: p.Card[]; class: string; name: string; value: number | null }[] = [];
	const add = (cards: p.Card[]) => {
		const named = nameHand(cards);
		cases.push({
			cards,
			class: named.class,
			name: named.name,
			value: cards.length >= 5 ? evaluate(cards.map(engineCard)) : null
		});
	};
	NAMED.forEach((text) => add(parse(text)));
	// Up to 30 of each class at each size from five to seven, and 20 at each smaller size.
	const kept = new Map<string, number>();
	for (let i = 0; i < 400_000; i++) {
		const size = 2 + rng.below(6);
		const cards = shuffled(rng).slice(0, size);
		const key = `${size} ${nameHand(cards).class}`;
		const room = size >= 5 ? 30 : 20;
		if ((kept.get(key) ?? 0) >= room) continue;
		kept.set(key, (kept.get(key) ?? 0) + 1);
		add(cards);
	}
	return cases;
}

// ---- Hands the engine plays, read back as a viewer's HandDetail.

const PEOPLE = ['Ann', 'Bob', 'Cy', 'Dee', 'Émile', '李雷', 'Zoë 7', 'Kai'];
const BOTS: [string, string][] = [
	['RiverMind Easy 2', 'heuristic'],
	['RiverMind Hard 1', 'hard'],
	['Calling bot 3', 'calling_station'],
	['Random bot 4', 'random']
];

interface Played {
	state: HandState;
	detail: p.HandDetail;
	/** Each decision on the way: the legal actions and the hand as the protocol sends them. */
	decisions: { legal: p.Legal; currentBet: number; pot: number }[];
}

function playHand(rng: Random, handNo: number): Played {
	const seats = 2 + rng.below(8);
	const config = randomConfig(rng);
	const stacks = randomStacks(seats, config, rng);
	const dealt = stacks.flatMap((stack, seat) => (stack ? [seat] : []));
	const button = choice(rng, dealt);
	let state = startHand(config, stacks, button, { rng });
	const decisions: Played['decisions'] = [];
	while (!isOver(state)) {
		const legal = legalActions(state);
		decisions.push({
			legal: {
				can_fold: legal.canFold,
				can_check: legal.canCheck,
				call: legal.call,
				raise_kind: legal.raiseKind,
				min_to: legal.minTo,
				max_to: legal.maxTo
			},
			currentBet: state.currentBet,
			pot: potTotal(state)
		});
		state = apply(state, randomAction(state, legal, rng));
	}
	const names = new Map<number, [string, string | null]>();
	for (const seat of dealt) {
		names.set(seat, uniform(rng) < 0.3 ? choice(rng, BOTS) : [choice(rng, PEOPLE), null]);
	}
	const played: PlayedHand = {
		handId: String(handNo),
		tableId: 't1',
		tableName: 'Test table',
		handNo,
		at: 1_700_000_000 + handNo,
		record: handRecord(state),
		seats: dealt.map((seat) => ({
			seat,
			playerId: `p${seat}`,
			name: names.get(seat)![0],
			bot: names.get(seat)![1],
			net: state.stacks[seat] - (stacks[seat] ?? 0)
		})),
		practice: false
	};
	const viewer = choice(rng, dealt);
	return { state, detail: handDetail(played, viewer), decisions };
}

/** What a hand shows a replay, so the kept hands cover every kind. */
function traits(detail: p.HandDetail): string[] {
	const found: string[] = [];
	found.push(detail.hand.showdown ? 'showdown' : 'fold-out');
	if (detail.posts.some((post) => post.kind === 'ante')) found.push('ante');
	if (detail.uncalled) found.push('uncalled');
	if (detail.pots.length === 2) found.push('side pot');
	if (detail.pots.length > 2) found.push('side pots');
	if (detail.pots.some((pot) => pot.winners.length > 1)) found.push('split');
	if (detail.pots.some((pot) => pot.eligible.length === 1)) found.push('uncovered');
	if (detail.posts.some((post) => post.all_in)) found.push('all-in post');
	const steps = buildReplay(detail);
	if (steps.some((step) => step.kind === 'tabled')) found.push('tabled');
	if (detail.hand.showdown && detail.seats.some((s) => !s.you && !s.shown && s.cards === null))
		found.push('mucked');
	if (detail.seats.length >= 7) found.push('seven or more seats');
	if (detail.seats.length === 2) found.push('heads-up');
	return found;
}

function playedHands(rng: Random) {
	const kept: Played[] = [];
	const counts = new Map<string, number>();
	for (let n = 1; n <= 20_000 && kept.length < 50; n++) {
		const hand = playHand(rng, n);
		const found = traits(hand.detail);
		// Every fifth hand is kept whatever it holds; the rest only for a trait still short.
		if (n % 10 !== 0 && !found.some((t) => (counts.get(t) ?? 0) < 4)) continue;
		for (const t of found) counts.set(t, (counts.get(t) ?? 0) + 1);
		kept.push(hand);
	}
	return { kept, counts };
}

// ---- Seats and events from the recorded sessions.

interface Recorded {
	views: p.TableView[];
}

function recorded(): Recorded {
	const document = JSON.parse(readFileSync(PROTOCOL, 'utf8')) as { server: p.ServerMessage[] };
	const views = document.server.flatMap((m) => (m.type === 'table' ? [m] : []));
	return { views: views.map((m) => m.view) };
}

const SEAT: p.SeatInfo = {
	seat: 0,
	name: 'Ann',
	kind: 'human',
	ref: 'r0',
	bot: null,
	stack: 1000,
	bet: 0,
	in_hand: true,
	folded: false,
	all_in: false,
	sitting_out: false,
	leaving: false,
	connected: true,
	has_cards: true,
	cards: null
};

function seatCases(views: p.TableView[]) {
	const infos: p.SeatInfo[] = [];
	for (const view of views) for (const seat of view.seats) if (seat) infos.push(seat);
	// Every combination of the flags a seat's word reads, for a person and a bot.
	for (let bits = 0; bits < 32; bits++) {
		for (const bot of [false, true]) {
			infos.push({
				...SEAT,
				seat: bits % 9,
				name: bot ? `RiverMind Easy ${bits % 9}` : `Player ${bits}`,
				kind: bot ? 'bot' : 'human',
				ref: bot ? null : `r${bits}`,
				bot: bot ? 'heuristic' : null,
				leaving: Boolean(bits & 1),
				sitting_out: Boolean(bits & 2),
				folded: Boolean(bits & 4),
				all_in: Boolean(bits & 8),
				connected: !(bits & 16)
			});
		}
	}
	infos.push({
		...SEAT,
		seat: 2,
		name: 'Claire',
		kind: 'bot',
		ref: null,
		bot: 'lifelike'
	});
	infos.push({
		...SEAT,
		seat: 1,
		name: 'Bob',
		mucked: true
	});
	const seen = new Set<string>();
	return infos
		.filter((info) => {
			const key = JSON.stringify(info);
			if (seen.has(key)) return false;
			seen.add(key);
			return true;
		})
		.map((info) => ({
			info,
			status: seatStatus(info),
			label: seatLabel(info, false),
			mine: seatLabel(info, true),
			avatar: avatarClass(info)
		}));
}

/** Events of every kind the hand log names, beside those the sessions recorded. */
const EVENTS: Omit<p.TableEvent, 'seq'>[] = [
	{ kind: 'hand_started', seat: 4, hand_no: 7 },
	{ kind: 'hand_started', seat: 0, hand_no: 1234 },
	{ kind: 'action', seat: 2, action: 'raise', amount: 600, added: 500 },
	{ kind: 'action', seat: 1, action: 'call', amount: 600, added: 550 },
	{ kind: 'action', seat: 1, action: 'call', amount: 600, added: 550, all_in: true },
	{ kind: 'action', seat: 3, action: 'check', amount: 0, added: 0 },
	{ kind: 'action', seat: 3, action: 'fold', amount: 0, added: 0 },
	{ kind: 'action', seat: 0, action: 'bet', amount: 900, added: 900, all_in: true },
	{ kind: 'action', seat: 5, action: 'bet', amount: 12500, added: 12500, all_in: false },
	{ kind: 'board', street: 'flop', cards: parse('As Kd 7c') },
	{ kind: 'board', street: 'turn' },
	{ kind: 'board', street: 'river' },
	{ kind: 'timed_out', seat: 6 },
	{ kind: 'seated', seat: 2, name: 'Bob', amount: 2000 },
	{ kind: 'seated', seat: 2, amount: 2000 },
	{ kind: 'left', seat: 7 },
	{ kind: 'sat_out', seat: 1, reason: 'away' },
	{ kind: 'sat_out', seat: 1, reason: 'asked' },
	{ kind: 'sat_out', seat: 1 },
	{ kind: 'sat_in', seat: 1 },
	{ kind: 'rebought', seat: 3, amount: 1500 },
	{ kind: 'rebuy_dropped', seat: 1, amount: 900 },
	{ kind: 'disconnected', seat: 8 },
	{ kind: 'connected', seat: 8 },
	{ kind: 'reserved', seat: 3, name: 'Cy' },
	{ kind: 'reserved', seat: 3 },
	{ kind: 'reservation_ended', seat: 3, reason: 'expired' },
	{ kind: 'reservation_ended', seat: 3, reason: 'taken' },
	{ kind: 'turn', seat: 2 },
	{ kind: 'hand_ended' },
	{ kind: 'leaving', seat: 1 },
	{ kind: 'waitlist', count: 2 },
	{ kind: 'sitting_out_next', seat: 0 },
	{ kind: 'sitting_out_next_bb', seat: 0 },
	{ kind: 'rebuy_pending', seat: 0, amount: 100 },
	{ kind: 'auto_rebuy', seat: 0, amount: 200 },
	{ kind: 'cards_shown', seat: 1, cards: parse('As Kd') },
	{ kind: 'cards_shown', seat: 1 },
	{ kind: 'cards_mucked', seat: 2 },
	{ kind: 'eliminated', seat: 4, name: 'Dee', reason: 'busted' },
	{ kind: 'eliminated', seat: 0, name: 'Ann', reason: 'left' },
	{ kind: 'level', amount: 100, added: 50, count: 0 },
	{ kind: 'level', amount: 200, added: 100, count: 20 },
	{ kind: 'tournament_finished' },
	{ kind: 'tournament_moved' },
	{ kind: 'table_paused', reason: 'paused' },
	{ kind: 'host_changed', seat: 1, name: 'Bob' },
	{ kind: 'run_it_twice_prompt', count: 2 },
	{ kind: 'run_it_twice_vote', seat: 0, reason: 'yes' },
	{ kind: 'run_it_twice_resolved', reason: 'twice' },
	{ kind: 'rabbit_hunt', seat: 0, street: 'turn', cards: parse('Qh') }
];

function eventCases(messages: p.TableMessage[]) {
	const cases: { event: p.TableEvent; names: (string | null)[]; text: string | null }[] = [];
	const nameOf = (names: (string | null)[]) => (seat: number) => names[seat] ?? `Seat ${seat + 1}`;
	const seen = new Set<string>();
	for (const message of messages) {
		const names = message.view.seats.map((s) => s?.name ?? null);
		for (const event of message.events) {
			const key = JSON.stringify([event, names]);
			if (seen.has(key)) continue;
			seen.add(key);
			cases.push({ event, names, text: describeEvent(event, nameOf(names)) });
		}
	}
	const names = [
		'Ann',
		'Bob',
		null,
		'RiverMind Easy 4',
		'Dee',
		'Émile',
		'Calling bot 2',
		null,
		'Kai'
	];
	EVENTS.forEach((event, i) => {
		const full = { seq: 1000 + i, ...event } as p.TableEvent;
		cases.push({ event: full, names, text: describeEvent(full, nameOf(names)) });
	});
	return cases;
}

function potCases(views: p.TableView[], hands: Played[]) {
	const cases: { result: p.HandResult; names: (string | null)[]; lines: string[] }[] = [];
	const line = (result: p.HandResult, names: (string | null)[]) =>
		cases.push({
			result,
			names,
			lines: potLines(result, (seat) => names[seat] ?? `Seat ${seat + 1}`)
		});
	const seen = new Set<string>();
	for (const view of views) {
		const result = view.hand?.result;
		if (!result) continue;
		const names = view.seats.map((s) => s?.name ?? null);
		const key = JSON.stringify([result, names]);
		if (seen.has(key)) continue;
		seen.add(key);
		line(result, names);
	}
	for (const { state, detail } of hands) {
		const names = state.startingStacks.map(
			(_, seat) => detail.seats.find((s) => s.seat === seat)?.name ?? null
		);
		const seats = state.startingStacks.length;
		line(
			{
				pots: detail.pots,
				uncalled: detail.uncalled,
				showdown: detail.hand.showdown,
				shown: detail.seats.filter((s) => s.shown).map((s) => s.seat),
				mucked: [],
				winnings: Array.from({ length: seats }, () => 0),
				net: Array.from({ length: seats }, () => 0)
			},
			names
		);
	}
	return cases;
}

// ---- Bets: presets, labels and clamping at the decisions of the played hands.

function betCases(hands: Played[], rng: Random) {
	const decisions = hands.flatMap((hand) => hand.decisions);
	const cases = [];
	for (let i = 0; i < decisions.length && cases.length < 400; i += 1 + rng.below(3)) {
		const { legal, currentBet, pot } = decisions[i];
		const hand = { current_bet: currentBet, pot } as p.HandInfo;
		const mid = Math.floor((legal.min_to + legal.max_to) / 2);
		const amounts = [
			-5,
			0,
			legal.min_to - 1,
			legal.min_to,
			mid + 0.7,
			legal.max_to,
			legal.max_to + 100,
			1e12,
			randint(rng, 0, legal.max_to * 2 + 10) + uniform(rng)
		];
		cases.push({
			legal,
			currentBet,
			pot,
			presets: presets(legal, hand),
			call: callLabel(legal),
			fractions: [0.5, 0.75, 1, 1 / 3].map((f) => ({
				fraction: f,
				to: potFraction(f, legal, hand)
			})),
			raises: [legal.min_to, mid, legal.max_to - 1, legal.max_to].map((amount) => ({
				amount,
				label: raiseLabel(legal, amount)
			})),
			clamps: amounts.map((amount) => ({ amount, to: clampAmount(amount, legal) }))
		});
	}
	return cases;
}

// ---- Faces and bots.

const CHAMPION: p.BotChampion = {
	name: 'hu-m1-s0-1024m',
	promoted: '2026-11-21',
	iterations: 1_024_000_000,
	stack_bb: 100,
	results: [
		{
			opponent: 'champion',
			label: 'hu-m1-s0-512m',
			hands: 200_000,
			bb_per_100: 1.25,
			ci95: [-0.05, 2.55]
		},
		{
			opponent: 'heuristic',
			label: 'RiverMind Easy',
			hands: 1_000_000,
			bb_per_100: 45.678,
			ci95: [43.25, 48.15]
		}
	]
};

function statsCases(rng: Random) {
	// The server rounds every rate to one decimal place; a few with more, and the edges.
	const tenth = (low: number, high: number) =>
		Math.round((low + uniform(rng) * (high - low)) * 10) / 10;
	const rate = () => (uniform(rng) < 0.1 ? null : tenth(0, 100));
	const all: p.StatsResponse[] = [
		{ hands: 0, net: 0, vpip: null, pfr: null, bb_per_100: null, practice_hands: 0 },
		{ hands: 0, net: 0, vpip: null, pfr: null, bb_per_100: null, practice_hands: 1 },
		{ hands: 1, net: 100, vpip: 100, pfr: 0, bb_per_100: 100, practice_hands: 2 },
		{ hands: 3, net: -150, vpip: 33.3, pfr: 33.3, bb_per_100: -50, practice_hands: 0 },
		{ hands: 1234, net: 1_234_567, vpip: 0, pfr: 0, bb_per_100: 1234.5, practice_hands: 1000 },
		{ hands: 10_000, net: -98_765, vpip: 99.9, pfr: 0.1, bb_per_100: -0.1, practice_hands: 12_345 },
		{ hands: 7, net: 0, vpip: 0.05, pfr: 12.25, bb_per_100: 0, practice_hands: 3 },
		{ hands: 9, net: 50, vpip: 66.7, pfr: 22.2, bb_per_100: 12.3456, practice_hands: 0 },
		{ hands: 12, net: -1, vpip: 8.3, pfr: 8.3, bb_per_100: -1000.25, practice_hands: 0 }
	];
	for (let i = 0; i < 40; i++) {
		all.push({
			hands: randint(rng, 1, 2_000_000),
			net: randint(rng, -5_000_000, 5_000_000),
			vpip: rate(),
			pfr: rate(),
			bb_per_100: uniform(rng) < 0.1 ? null : tenth(-3000, 3000),
			practice_hands: randint(rng, 0, 3) === 0 ? 0 : randint(rng, 1, 50_000)
		});
	}
	return {
		title: STATS_TITLE,
		note: STATS_NOTE,
		none: NO_STATS,
		cases: all.map((stats) => ({
			stats,
			lines: statLines(stats),
			practice: practiceLine(stats)
		}))
	};
}

/** The words of the analytics, the leaderboards and friends (P11.3, P11.4), over made-up figures. */
function socialCases(rng: Random) {
	const pick = <T>(items: readonly T[]) => items[randint(rng, 0, items.length - 1)];
	const analytics: p.AnalyticsResponse[] = [];
	for (let n = 0; n < 12; n++) {
		const rows: AnalyticsHand[] = [];
		const size = n === 0 ? 0 : randint(rng, 1, n * 40);
		for (let i = 0; i < size; i++) {
			const bigBlind = pick([2, 50, 100, 400]);
			const streetSeen = randint(rng, 0, 3);
			const showdown = streetSeen === 3 && uniform(rng) < 0.5;
			const chance = uniform(rng) < 0.2;
			rows.push({
				handId: String(size - i),
				at: 1_796_000_000 + i * 60,
				net: randint(rng, -40, 40) * bigBlind,
				stats: {
					bigBlind,
					vpip: uniform(rng) < 0.3,
					pfr: uniform(rng) < 0.2,
					position: pick(POSITIONS),
					threeBetChance: chance,
					threeBet: chance && uniform(rng) < 0.3,
					streetSeen,
					showdown,
					showdownWon: showdown && uniform(rng) < 0.5,
					pot: randint(rng, 1, 400) * bigBlind,
					bets: [randint(rng, 0, 2), randint(rng, 0, 1), randint(rng, 0, 1)],
					calls: [randint(rng, 0, 2), randint(rng, 0, 1), randint(rng, 0, 1)]
				}
			});
		}
		analytics.push(analyticsOf(rows, statsFromGroups([], 0)));
	}
	const you = (place: number | null, hands: number, unlisted: string | null): p.LeaderboardYou => ({
		place,
		hands,
		net: randint(rng, -90_000, 90_000),
		bb_per_100: uniform(rng) < 0.2 ? null : Math.round((uniform(rng) * 400 - 200) * 10) / 10,
		unlisted
	});
	const yous = [
		you(1, 120, null),
		you(1234, 5_000, null),
		you(null, 0, 'Guests are not listed. Sign in and choose a username to appear.'),
		you(null, 7, 'Play 13 hands in this period to be listed.'),
		{ ...you(null, 1, null), net: 0, bb_per_100: null }
	];
	const presences: (p.Presence | null)[] = ['offline', 'online', 'playing', 'playing', null];
	const friends: p.Friend[] = [
		...presences.map((presence, i) => ({
			ref: `r${i}`,
			name: `Friend_${i}`,
			status: 'friends' as const,
			since: 1_796_000_000,
			presence: presence ?? 'offline',
			table_name: presence === 'playing' && i === 2 ? 'Table 7' : null
		})),
		{ ref: 'in', name: 'Asker', status: 'incoming', since: 1, presence: null, table_name: null },
		{ ref: 'out', name: 'Asked', status: 'outgoing', since: 1, presence: null, table_name: null }
	];
	const table = (name: string, seats: number, small: number, big: number): p.TableSummary => ({
		table_id: 't1',
		name,
		seat_count: seats,
		small_blind: small,
		big_blind: big,
		min_buy_in: big * 40,
		max_buy_in: big * 100,
		private: false,
		people: 1,
		bots: 0,
		free_seats: seats - 1,
		bot_seats: 0,
		holds: 0,
		waitlist: 0,
		hand_no: 3,
		seated: false,
		hold: null,
		waitlist_position: null,
		blocked: false
	});
	const invites: p.FriendInvite[] = [
		{ code: 'a', from: 'Ann_A', table: table('Table 1', 6, 25, 50), at: 1, expires_at: 901 },
		{ code: 'b', from: 'Bo', table: table('High rollers', 9, 1000, 2000), at: 1, expires_at: 901 }
	];
	const profile = (over: Partial<p.PublicProfile>): p.PublicProfile => ({
		name: 'Cy_C',
		ref: 'r',
		since: 1_796_000_000,
		listed: true,
		stats: { hands: 10, vpip: 20, pfr: 10, bb_per_100: 5.5 },
		badges: [],
		relation: null,
		you: false,
		mutual_hands: 0,
		mutual_tables: 0,
		...over
	});
	const profiles = [
		profile({ you: true }),
		profile({}),
		profile({ relation: 'friends', mutual_hands: 1, mutual_tables: 1 }),
		profile({ relation: 'incoming', mutual_hands: 1234, mutual_tables: 5 }),
		profile({ relation: 'outgoing', mutual_hands: 2, mutual_tables: 1 })
	];
	const a = analyticsWords;
	return {
		analytics: {
			title: a.ANALYTICS_TITLE,
			note: a.ANALYTICS_NOTE,
			graphTitle: a.GRAPH_TITLE,
			graphChips: a.GRAPH_CHIPS,
			graphBb: a.GRAPH_BB,
			positionsTitle: a.POSITIONS_TITLE,
			streetsTitle: a.STREETS_TITLE,
			potsTitle: a.POTS_TITLE,
			noPots: a.NO_POTS,
			badgesTitle: a.BADGES_TITLE,
			badgesNote: a.BADGES_NOTE,
			cases: analytics.map((x) => ({
				analytics: x,
				lines: a.analyticsLines(x),
				positions: a.positionRows(x),
				streets: a.streetRows(x),
				streaks: a.streakLines(x.streaks),
				pots: x.biggest_pots.map((pot) => a.potLine(pot.pot, pot.net, pot.big_blind))
			}))
		},
		leaderboard: {
			title: a.LEADERBOARD_TITLE,
			note: a.LEADERBOARD_NOTE,
			none: a.NO_ENTRIES,
			periods: (['day', 'week', 'all'] as const).map((period) => ({
				period,
				label: a.PERIOD_LABELS[period]
			})),
			ranks: (['net', 'bb'] as const).map((rank) => ({ rank, label: a.RANK_LABELS[rank] })),
			cases: yous.flatMap((y) =>
				(['net', 'bb'] as const).map((rank) => ({
					you: y,
					rank,
					value: a.entryValue(y, rank),
					line: a.youLine(y, rank)
				}))
			)
		},
		friends: {
			title: friendWords.FRIENDS_TITLE,
			note: friendWords.FRIENDS_NOTE,
			none: friendWords.NO_FRIENDS,
			invitesTitle: friendWords.INVITES_TITLE,
			hidden: friendWords.HIDDEN_PROFILE,
			friends: friends.map((friend) => ({ friend, line: friendWords.friendLine(friend) })),
			invites: invites.map((invite) => ({ invite, text: friendWords.inviteText(invite) })),
			profiles: profiles.map((x) => ({
				profile: x,
				mutual: friendWords.mutualLine(x),
				action: friendWords.relationAction(x)
			}))
		}
	};
}

function faceCases(rng: Random) {
	const rates = [
		0, -0, 0.25, -0.25, 0.05, -0.05, 0.15, 1.45, 2.675, 12.35, -3.25, 100.95, 1e-9, -1e-9, 0.95,
		-0.95, 99.95, 1234.5678, 45.678, -0.04999
	];
	for (let i = 0; i < 60; i++) rates.push(Math.round((uniform(rng) * 400 - 200) * 1000) / 1000);
	for (let i = 0; i < 20; i++) rates.push(uniform(rng) * 20 - 10);
	const champions: p.BotChampion[] = [
		CHAMPION,
		{ ...CHAMPION, results: [CHAMPION.results[0]] },
		{ ...CHAMPION, results: [] },
		{
			...CHAMPION,
			name: '6max-s1-s0-3600m',
			seats: [3, 4, 5, 6],
			results: [
				{
					opponent: 'heuristic',
					label: 'RiverMind Easy',
					hands: 12_345,
					bb_per_100: -2.5,
					ci95: [-9.95, 4.95]
				}
			]
		},
		// Measured against RiverMind Hard too: a Medium that lost to it, a Lifelike that won,
		// a result of exactly nothing, and Hard as the only matchup.
		{
			...CHAMPION,
			results: [
				{
					opponent: 'heuristic',
					label: 'RiverMind Easy',
					hands: 12_000,
					bb_per_100: 81.89,
					ci95: [57.97, 105.81]
				},
				{
					opponent: 'calling_station',
					label: 'Calling bot',
					hands: 12_000,
					bb_per_100: 310.19,
					ci95: [287.79, 332.59]
				},
				{
					opponent: 'hard',
					label: 'RiverMind Hard',
					hands: 12_000,
					bb_per_100: -68.54,
					ci95: [-93.43, -43.65]
				}
			]
		},
		{
			...CHAMPION,
			results: [
				{
					opponent: 'hard',
					label: 'RiverMind Hard',
					hands: 100_000,
					bb_per_100: 15.26,
					ci95: [5.2, 25.31]
				},
				{
					opponent: 'heuristic',
					label: 'RiverMind Easy',
					hands: 100_000,
					bb_per_100: 108.18,
					ci95: [93.53, 122.83]
				}
			]
		},
		{
			...CHAMPION,
			results: [
				{
					opponent: 'heuristic',
					label: 'RiverMind Easy',
					hands: 3_600,
					bb_per_100: 0.05,
					ci95: [-0.05, 0.15]
				},
				{
					opponent: 'hard',
					label: 'RiverMind Hard',
					hands: 3_600,
					bb_per_100: 0,
					ci95: [-0.25, 0.25]
				}
			]
		},
		{
			...CHAMPION,
			results: [
				{
					opponent: 'hard',
					label: 'RiverMind Hard',
					hands: 3_600,
					bb_per_100: -2.675,
					ci95: [-9.95, 4.95]
				}
			]
		}
	];
	const seatLists = [
		[2],
		[6],
		[9],
		[2, 3, 4, 5, 6],
		[3, 4, 5, 6],
		[7, 8, 9],
		[2, 6, 9],
		[2, 4],
		[2, 3]
	];
	const kinds = [
		null,
		'',
		'heuristic',
		'medium',
		'hard',
		'lifelike',
		'random',
		'calling_station',
		'new_kind',
		'deep_blue_2',
		'x'
	];
	const names = [
		'RiverMind Easy 4',
		'RiverMind Hard 1',
		'RiverMind Medium 12',
		'Calling bot 2',
		'Random bot 9',
		'RiverMind',
		'RiverMind ',
		'RiverMind bot',
		'RiverMind 3',
		'bot',
		' bot',
		'Ann',
		'Ann 12',
		'Ann bot',
		'Ann bot 2 bot',
		'a 12 3',
		'Zoë 7',
		'李雷',
		'Émile bot 3',
		'7',
		' 3',
		'x'
	];
	const people = [
		'Ann',
		'Bob',
		'Émile',
		'李雷',
		'Zoë',
		'🂡 King',
		'a',
		'',
		'RiverMind fan',
		'Player 1234'
	];
	for (let i = 0; i < 30; i++) people.push(`Guest ${rng.below(100_000)}`);
	const amounts = [
		0, 1, 49, 50, 99, 100, 101, 299, 300, 999, 1000, 2499, 2500, 5999, 6000, 100_000
	];
	return {
		winRates: rates.map((value) => ({ value, text: winRate(value) })),
		championLines: champions.map((champion) => ({ champion, text: championLine(champion) })),
		seatsNotes: seatLists.map((seats) => ({ seats, text: seatsNote(seats) })),
		botLabels: kinds.map((kind) => ({ kind, text: botLabel(kind) })),
		podNames: names.map((name) => ({ name, parts: podName(name) })),
		personAvatars: people.map((name) => ({ name, avatar: personAvatar(name) })),
		chips: [100, 2, 1, 0, 50].flatMap((big) =>
			amounts.map((amount) => ({ amount, big, chip: chipFor(amount, big) }))
		)
	};
}

// ---- The lobby (P5D.6): bot notes, the practice and wallet notes, listed tables.

function lobbyCases(rng: Random) {
	const bots: p.BotOption[] = [
		{ kind: 'random', label: 'Random bot' },
		{ kind: 'calling_station', label: 'Calling bot' },
		{ kind: 'heuristic', label: 'RiverMind Easy' },
		{
			kind: 'medium',
			label: 'RiverMind Medium',
			seats: [2, 3, 4, 5, 6, 7, 8, 9],
			champion: CHAMPION
		},
		{ kind: 'hard', label: 'RiverMind Hard', seats: [2, 3, 4, 5, 6], champion: CHAMPION },
		{
			kind: 'lifelike',
			label: 'RiverMind Lifelike',
			seats: [2, 3, 4, 5, 6, 7, 8, 9],
			champion: CHAMPION
		},
		{ kind: 'six_only', label: 'Six', seats: [3, 4, 5, 6], champion: CHAMPION },
		{ kind: 'new_kind', label: 'New', seats: [9] }
	];
	const balances = [null, 0, 1, 3999, 4000, 6999, 7000, 9999, 10_000, 20_000, 1_000_000];
	const tables: p.TableSummary[] = [];
	const names = ['Ann’s table', 'Table 12', 'Zoë’s table', '李雷 table'];
	for (let i = 0; i < 80; i++) {
		const seatCount = 2 + rng.below(8);
		const people = rng.below(seatCount + 1);
		const bots = rng.below(seatCount - people + 1);
		const free = rng.below(seatCount - people - bots + 1);
		const big = choice(rng, [2, 20, 100, 1000, 5000]);
		const position = rng.below(4) === 0 ? 1 + rng.below(5) : null;
		const holdKind = rng.below(6);
		tables.push({
			table_id: `t${i}`,
			name: names[i % names.length],
			seat_count: seatCount,
			small_blind: big / 2,
			big_blind: big,
			min_buy_in: big * 40,
			max_buy_in: big * 100,
			private: rng.below(5) === 0,
			people,
			bots,
			free_seats: free,
			bot_seats: rng.below(bots + 1),
			holds: seatCount - people - bots - free,
			waitlist: rng.below(3) === 0 ? rng.below(6) : 0,
			hand_no: rng.below(500),
			seated: rng.below(8) === 0,
			hold:
				holdKind === 0
					? { seat: 1, name: 'Ann', ready: true, until: 1_800_000_000.5 }
					: holdKind === 1
						? { seat: 0, name: 'Ann', ready: false, until: null }
						: null,
			waitlist_position: position,
			blocked: rng.below(9) === 0
		});
	}
	return {
		bots: bots.map((bot) => ({ bot, note: botNote(bot), trained: trainedNote(bot.kind) })),
		practiceBots: practiceBots(bots).map((b) => b.kind),
		botsFor: [2, 3, 4, 5, 6, 7, 8, 9].map((seats) => ({
			seats,
			kinds: botsFor(bots, seats).map((b) => b.kind)
		})),
		practiceNotes: [null, 10_000, 300, 1_234_567, 0].map((stack) => ({
			stack,
			text: practiceNote(stack ?? undefined)
		})),
		walletHint: WALLET_HINT,
		playNowNote: PLAY_NOW_NOTE,
		practiceSetupNote: PRACTICE_SETUP_NOTE,
		setupNote: SETUP_NOTE,
		friendNote: FRIEND_NOTE,
		privateNote: PRIVATE_NOTE,
		inviteClosedNote: INVITE_CLOSED_NOTE,
		buyIns: [2, 20, 100, 1000, 5000].flatMap((big) =>
			balances.map((balance) => ({
				big,
				balance,
				affordable: affordableBuyIns(big, balance),
				labels: BUY_INS.map((blinds) => buyInLabel(blinds, big))
			}))
		),
		tables: tables.map((table) => ({
			table,
			seats: seatsText(table),
			pips: pips(table),
			detail: tableDetail(table),
			room: hasRoom(table),
			invite: inviteLine(table),
			short: balances.map((balance) => inviteShort(table, balance)),
			choices: balances.map((balance) => ({ balance, choice: tableChoice(table, balance) }))
		})),
		inviteLinks: [
			['https://rivermindpoker.com', 'Ab3-x_9'],
			['http://127.0.0.1:4380', 'a b/c?d=e&f#g'],
			['https://rivermindpoker.com', 'Zoë~李.']
		].map(([origin, code]) => ({ origin, code, link: inviteLink(origin, code) }))
	};
}

// ---- The table (P5D.7): where the seats and bets go, the clocks, and what the table
// works out from a view to show.

function layoutCases() {
	const shapes: Shape[] = ['tall', 'wide'];
	const tables = [];
	for (let count = 2; count <= 9; count++) {
		tables.push({
			count,
			shapes: shapes.map((shape) => ({
				shape,
				places: places(count, shape).map((spot, place) => ({
					spot,
					side: sideOf(spot, place),
					bet: betSpot(spot, place, shape)
				}))
			})),
			placeOf: [null, 0, 1, count - 1].flatMap((anchor) =>
				Array.from({ length: count }, (_, seat) => ({
					seat,
					anchor,
					place: placeOf(seat, anchor, count)
				}))
			)
		});
	}
	const turn = { started: 1000, deadline: 1020, final: 1050 };
	const clocks = [
		990, 1000, 1000.4, 1007.25, 1019.9, 1020, 1020.1, 1035.5, 1049.99, 1050, 1060
	].map((now) => ({ turn, now, left: clockLeft(turn, now) }));
	const noBank = { started: 500, deadline: 515, final: 515 };
	clocks.push(
		...[500, 507.5, 515, 520].map((now) => ({ turn: noBank, now, left: clockLeft(noBank, now) }))
	);
	const instant = { started: 10, deadline: 10, final: 25 };
	clocks.push(
		...[5, 10, 12.5].map((now) => ({ turn: instant, now, left: clockLeft(instant, now) }))
	);
	return { tables, clocks };
}

/** Views as the viewer may stand at a table: seated, sitting out, holding a seat, in line, watching. */
function tableViews(views: p.TableView[]): p.TableView[] {
	const out: p.TableView[] = [];
	const seen = new Set<string>();
	const add = (view: p.TableView) => {
		const key = JSON.stringify(view);
		if (seen.has(key)) return;
		seen.add(key);
		out.push(view);
	};
	for (const view of views) {
		add(view);
		const free = view.seats.findIndex((s) => s === null);
		const mine = view.you.seat;
		if (mine !== null && view.seats[mine]) {
			const me = view.seats[mine]!;
			const seats = (stack: number) =>
				view.seats.map((s, i) => (i === mine && s ? { ...s, stack } : s));
			add({ ...view, you: { ...view.you, sitting_out: true } });
			add({ ...view, you: { ...view.you, pending_rebuy: 250 } });
			if (view.hand?.result) {
				add({ ...view, you: { ...view.you, can_show: true, can_muck: true } });
				add({
					...view,
					hand: { ...view.hand, result: { ...view.hand.result, showdown: false } },
					you: { ...view.you, can_show: true, can_muck: true }
				});
			}
			add({ ...view, seats: seats(0) });
			add({ ...view, seats: seats(0), hand: view.hand ? { ...view.hand, result: null } : null });
			add({ ...view, seats: seats(me.stack + 1) });
		}
		const watching = {
			...view,
			you: { ...view.you, seat: null, legal: null, sitting_out: false, cards: null }
		} as p.TableView;
		add(watching);
		add({ ...watching, you: { ...watching.you, waitlist_position: 3 } });
		if (free >= 0) {
			const holds = [{ seat: free, name: 'Ann', ready: true, until: 1_800_000_000.5 }];
			add({
				...watching,
				holds,
				you: { ...watching.you, hold: holds[0] }
			});
			add({
				...watching,
				holds: [{ ...holds[0], ready: false, until: null }],
				you: { ...watching.you, hold: { ...holds[0], ready: false, until: null } }
			} as p.TableView);
			add({ ...watching, holds });
		}
	}
	return out;
}

function tableCases(messages: p.TableMessage[]) {
	// Forty views spread over the session, each in every way the viewer may stand there.
	const step = Math.max(1, Math.floor(messages.length / 40));
	const views = tableViews(messages.filter((_, i) => i % step === 0).map((m) => m.view));
	const cases = views.map((view) => ({
		view,
		names: view.seats.map((_, seat) => nameOf(view, seat)),
		inHand: inHand(view),
		myTurn: myTurn(view),
		waitingFor: waitingFor(view),
		rebuyRoom: rebuyRoom(view),
		busted: busted(view),
		dealtIn: dealtIn(view),
		reviewable: reviewable(view),
		canShow: canShowCards(view),
		canMuckAuto: canMuckCards(view, true),
		canMuckPrompt: canMuckCards(view, false),
		room: hasSeatRoom(view),
		empty: view.seats.map((_, seat) => emptySeat(view, seat)),
		handLine: handLine(view),
		dockLine: dockLine(view),
		preActions: offersPreActions(view),
		joinLines: [
			[null, false],
			[null, true],
			[12, false],
			[0, true]
		].map(([holdLeft, short]) => ({
			holdLeft,
			short,
			text: joinLine(view, holdLeft as number | null, short as boolean)
		})),
		buyInHint: buyInHint(view),
		refill: refillText(view),
		pendingRebuy: pendingRebuyText(view),
		turnText: turnText(view)
	}));
	// The hand log as it grows over the recorded session, each event naming the player
	// in its seat when it happened.
	const logs: { log: unknown[]; view: p.TableView; lines: { seq: number; text: string }[] }[] = [];
	const log: { event: p.TableEvent; who: string | null }[] = [];
	messages.forEach((message, i) => {
		for (const event of message.events) {
			const seat = event.seat;
			const who =
				seat === null || seat === undefined ? null : (message.view.seats[seat]?.name ?? null);
			log.push({ event, who });
		}
		// The connection keeps the newest 60 events (TableConnection.logLimit).
		log.splice(0, Math.max(0, log.length - 60));
		if (i % step === 0 || i === messages.length - 1) {
			const entries = log.map(({ event, who }) => ({ ...event, who }));
			logs.push({
				log: [...log],
				view: message.view,
				lines: logLines(entries, message.view)
			});
		}
	});
	// What a screen reader hears of each event, with the view it came with (P5D.13): every
	// message with a board or a hand's end, and every eighth of the rest that has events.
	const spoken = messages
		.filter(
			(message, i) =>
				message.events.some((e) => e.kind === 'board' || e.kind === 'hand_ended') ||
				(message.events.length > 0 && i % 8 === 0)
		)
		.map((message) => {
			const entries = message.events.map((event) => {
				const seat = event.seat;
				const who =
					seat === null || seat === undefined ? null : (message.view.seats[seat]?.name ?? null);
				return { event, who };
			});
			return {
				view: message.view,
				entries,
				texts: entries.map(({ event, who }) => spokenEvent({ ...event, who }, message.view))
			};
		});
	return {
		cases,
		logs,
		spoken,
		emptyText: EMPTY_SEAT_TEXT,
		noHand: [null, 1, 42].map((handNo) => ({ handNo, text: noHandText(handNo) }))
	};
}

// ---- An all-in runout a street at a time (P6A.16): which boards a finished hand shows,
// the view at each, and the hand log meanwhile.

function runoutCases(messages: p.TableMessage[]) {
	const streets = [null, 'pre-flop', 'flop', 'turn', 'river', 'showdown'];
	const steps = streets.flatMap((street) =>
		[0, 3, 4, 5].map((board) => ({
			street,
			board,
			steps: runoutSteps(street, board),
			before: boardBeforeRunout(street, board)
		}))
	);
	// Each finished hand of the session once, with its last action on each street in
	// turn, so that every kind of runout comes up.
	const seen = new Set<number>();
	const views: p.TableView[] = [];
	for (const { view } of messages) {
		const hand = view.hand;
		if (!hand?.result || seen.has(hand.hand_no)) continue;
		seen.add(hand.hand_no);
		views.push(view);
		const last = hand.actions.at(-1);
		if (!last) continue;
		for (const street of ['pre-flop', 'flop', 'turn'] as const) {
			views.push({
				...view,
				hand: { ...hand, actions: [...hand.actions.slice(0, -1), { ...last, street }] }
			});
		}
	}
	const cases = views.map((view) => {
		const boards = runoutBoards(view);
		return { view, boards, staged: boards.map((board) => runoutView(view, board)) };
	});
	expect(cases.filter((c) => c.boards.length === 3).length).toBeGreaterThan(2);
	expect(cases.filter((c) => c.boards.length === 0).length).toBeGreaterThan(2);
	const step = Math.max(1, Math.floor(messages.length / 20));
	const log: { event: p.TableEvent; who: string | null }[] = [];
	const logs: { log: unknown[]; kept: number }[] = [];
	messages.forEach((message, i) => {
		for (const event of message.events) log.push({ event, who: null });
		log.splice(0, Math.max(0, log.length - 60));
		if (i % step === 0) {
			logs.push({ log: [...log], kept: runoutLog(log.map(({ event }) => event)).length });
		}
	});
	return { beat: RUNOUT_BEAT, steps, cases, logs };
}

// ---- The fixture.

describe('the iPhone app display fixture', () => {
	// Replaying every recorded hand takes seconds, more on a busy machine: a minute is allowed.
	it('holds what the page shows for seeded cases of every kind', () => {
		const rng = seededRandom(20261127);
		const hands = handCases(rng);
		const classes = new Set(hands.map((h) => h.class));
		expect([...classes].sort()).toEqual([...HAND_CLASSES].sort());

		const { kept, counts } = playedHands(seededRandom(5_400_004));
		for (const trait of [
			'showdown',
			'fold-out',
			'ante',
			'uncalled',
			'side pot',
			'side pots',
			'split',
			'uncovered',
			'all-in post',
			'tabled',
			'mucked',
			'seven or more seats',
			'heads-up'
		]) {
			expect(counts.get(trait) ?? 0, `played hands with ${trait}`).toBeGreaterThanOrEqual(2);
		}
		const replays = kept.map(({ detail }) => {
			const steps = buildReplay(detail);
			return { detail, steps, stages: steps.map(stageOf) };
		});
		const actions = kept
			.flatMap(({ detail }) => detail.actions)
			.filter((_, i) => i % 3 === 0)
			.map((action) => ({ action, text: describeAction(action, 'Ann') }));

		const { views } = recorded();
		const messages = (
			JSON.parse(readFileSync(PROTOCOL, 'utf8')) as { server: p.ServerMessage[] }
		).server.flatMap((m) => (m.type === 'table' ? [m] : []));

		const keys = ['ArrowLeft', 'ArrowRight', 'Home', 'End', 'ArrowUp', 'Enter', ' ', 'a'];
		const document = {
			note: 'Written by web/src/lib/server/api/ios-display.spec.ts (pnpm ios:fixtures) from the page’s display code. Do not edit.',
			hands,
			bets: betCases(kept, seededRandom(77)),
			events: eventCases(messages),
			pots: potCases(views, kept),
			seats: seatCases(views),
			faces: faceCases(seededRandom(31)),
			lobby: lobbyCases(seededRandom(41)),
			layout: layoutCases(),
			table: tableCases(messages),
			runout: runoutCases(messages),
			content: {
				tableRules: TABLE_RULES,
				botRules: BOT_RULES,
				conduct: CONDUCT,
				botsLead: BOTS_LEAD,
				simpleBots: SIMPLE_BOTS,
				botCaveats: BOT_CAVEATS,
				lifelikeAbout: LIFELIKE_ABOUT,
				lifelikeReportPath: LIFELIKE_REPORT_PATH,
				easyMediumReportPath: EASY_MEDIUM_REPORT_PATH,
				hardAdaptationAbout: HARD_ADAPTATION_ABOUT,
				hardAdaptationReportPath: HARD_ADAPTATION_REPORT_PATH,
				measured: [2, 3, 6, 9].map((seats) => ({ seats, text: measuredText(seats) })),
				repository: REPOSITORY
			},
			stats: statsCases(seededRandom(62)),
			settings: {
				preActions: PRE_ACTIONS.map((choice) => ({
					choice,
					text: PRE_ACTION_TEXT[choice],
					hint: PRE_ACTION_HINT[choice],
					moves: [
						{
							can_fold: false,
							can_check: true,
							call: 0,
							raise_kind: 'bet',
							min_to: 100,
							max_to: 900
						},
						{
							can_fold: true,
							can_check: false,
							call: 50,
							raise_kind: 'raise',
							min_to: 200,
							max_to: 900
						},
						{ can_fold: true, can_check: false, call: 900, raise_kind: null, min_to: 0, max_to: 0 }
					].map((legal) => ({ legal, move: preActionMove(choice, legal as p.Legal) }))
				})),
				speeds: SPEEDS.map((speed) => ({ speed, text: SPEED_TEXT[speed] })),
				speedHint: SPEED_HINT,
				autoMuckHint: AUTO_MUCK_HINT,
				shortcuts: SHORTCUTS
			},
			replays,
			actions,
			stepKeys: keys.flatMap((key) =>
				[
					[0, 5],
					[2, 5],
					[4, 5],
					[0, 1]
				].map(([index, count]) => ({ key, index, count, to: stepForKey(key, index, count) }))
			),
			cards: DECK.map((card) => ({ card, name: cardName(card), short: shortCard(card) })),
			voice: {
				about: VOICE_ABOUT,
				reconnecting: VOICE_RECONNECTING,
				codeHint: VOICE_CODE_HINT,
				strangers: VOICE_STRANGERS,
				silenced: silencedText('Tue 9:41 PM'),
				quality: QUALITY_TEXT,
				bitrate: Object.entries(BITRATE_TEXT).map(([rate, text]) => ({ rate: Number(rate), text })),
				seatStates: SEAT_VOICE_TEXT,
				seatTexts: (['talking', 'muted', 'deafened', 'listening', 'out'] as const).flatMap(
					(state) =>
						[
							[false, false],
							[true, false],
							[false, true],
							[true, true]
						].map(([speaking, mutedByMe]) => ({
							state,
							speaking,
							mutedByMe,
							text: seatVoiceText({ state, speaking, mutedByMe })
						}))
				),
				segments: LEVEL_SEGMENTS,
				levels: [
					0, 1e-9, 0.001, 0.0011, 0.002, 0.01, 0.0316, 0.05, 0.1, 0.3162, 0.5, 0.9, 1, 1.5
				].map((level) => ({ level, lit: litSegments(level) }))
			},
			safety: {
				reactions: REACTIONS,
				reportReasons: REPORT_REASONS,
				voiceReportNote: VOICE_REPORT_NOTE,
				relations: (['block', 'mute', null] as const).map((kind) => ({
					kind,
					text: relationText(kind)
				}))
			},
			coach: {
				title: COACH_TITLE,
				disclaimer: COACH_DISCLAIMER,
				practiceOnly: COACH_PRACTICE_ONLY,
				botHeading: COACH_BOT_HEADING,
				replayButton: COACH_REPLAY_BUTTON,
				replayLifelikeButton: COACH_REPLAY_LIFELIKE_BUTTON,
				setupNote: COACH_SETUP_NOTE,
				drills: DRILLS,
				ratings: (['solid', 'mixed', 'unusual'] as const).map((rating) => ({
					rating,
					label: RATING_LABELS[rating]
				})),
				probs: [0, 0.004, 0.005, 0.255, 0.5, 0.744, 0.996, 1].map((p) => ({
					p,
					text: formatProb(p)
				})),
				statsLines: [
					EMPTY_COACH_STATS,
					recordCoachRating(EMPTY_COACH_STATS, 'solid'),
					recordCoachRating(
						recordCoachRating(recordCoachRating(EMPTY_COACH_STATS, 'solid'), 'mixed'),
						'unusual'
					)
				].map((s) => ({ ...s, line: coachStatsLine(s) }))
			},
			social: socialCases(seededRandom(113))
		};
		const list = (items: readonly unknown[]) =>
			items.length ? `[\n${items.map((i) => JSON.stringify(i)).join(',\n')}\n]` : '[]';
		const text =
			'{\n' +
			Object.entries(document)
				.map(([key, value]) =>
					Array.isArray(value)
						? `${JSON.stringify(key)}:${list(value)}`
						: `${JSON.stringify(key)}:${JSON.stringify(value)}`
				)
				.join(',\n') +
			'}\n';

		if (process.env.IOS_FIXTURES === 'write') writeFileSync(FIXTURE, text);
		let committed = '';
		try {
			committed = readFileSync(FIXTURE, 'utf8');
		} catch {
			// missing: fails below
		}
		expect(committed === text, 'the iOS display fixture is stale: run pnpm ios:fixtures').toBe(
			true
		);
	}, 60_000);
});
