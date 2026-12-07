// The tournament words (P11.6), the same sentences as TournamentWordsTests.swift.
import { describe, expect, it } from 'vitest';
import type { TableSummary, TournamentInfo } from '../protocol-v2.ts';
import {
	bountyText,
	canStart,
	clockText,
	countdownText,
	durationText,
	fieldChoice,
	hudStatusBadge,
	liveTableMetrics,
	lobbyAction,
	MTT_BOTS,
	nextLevelLine,
	ordinal,
	placeLine,
	prizeLine,
	recurrenceLabel,
	seatBountyMap,
	speedChoice,
	statusLine,
	STRUCTURE_PRESETS,
	structureLabel,
	tableToFollow,
	TOURNAMENT_NOTE,
	tournamentTag,
	trophiesLine,
	yourResult,
	type TournamentDetailResponse
} from './tournament.ts';

function info(over: Partial<TournamentInfo> = {}): TournamentInfo {
	return {
		status: 'running',
		buy_in: 1000,
		start_stack: 1500,
		level_seconds: 180,
		level: 3,
		small_blind: 25,
		big_blind: 50,
		ante: 0,
		next: { small_blind: 50, big_blind: 100, ante: 0 },
		next_level_at: 1000 + 151,
		started_at: 500,
		finished_at: null,
		seats: 6,
		entrants: 6,
		left: 4,
		pool: 6000,
		payouts: [3900, 2100],
		places: [],
		host: false,
		fill: 'heuristic',
		...over
	};
}

describe('tournament words', () => {
	it('says where a tournament stands and when the blinds go up', () => {
		expect(ordinal(1)).toBe('1st');
		expect(ordinal(2)).toBe('2nd');
		expect(ordinal(3)).toBe('3rd');
		expect(ordinal(11)).toBe('11th');
		expect(ordinal(22)).toBe('22nd');
		expect(clockText(1000 + 151, 1000)).toBe('2:31');
		expect(clockText(999, 1000)).toBe('0:00');
		expect(statusLine(info())).toBe('Level 3 · 25/50 · 4 of 6 left');
		expect(statusLine(info({ ante: 10, small_blind: 75, big_blind: 150 }))).toBe(
			'Level 3 · 75/150 ante 10 · 4 of 6 left'
		);
		expect(statusLine(info({ status: 'registering', entrants: 2 }))).toBe(
			'Registering · 2 of 6 seats taken'
		);
		expect(nextLevelLine(info(), 1000)).toBe('Next 50/100 in 2:31');
		expect(nextLevelLine(info({ next: null }), 1000)).toBeNull();
		expect(prizeLine(info())).toBe('Buy-in 1,000 · pool 6,000 · pays 1st 3,900, 2nd 2,100');
		expect(prizeLine(info({ buy_in: 0, pool: 0, payouts: [] }))).toBe(
			'Free entry · plays for places, not chips'
		);
		expect(speedChoice(180)).toBe('Turbo · 3-minute levels');
		expect(speedChoice(300)).toBe('Regular · 5-minute levels');
		expect(tournamentTag(info())).toBe('Level 3');
		expect(tournamentTag(info({ status: 'registering', entrants: 2 }))).toBe('Sit & Go · 2/6');
	});

	it('lists the places and the viewer’s result', () => {
		const places = [
			{ place: 1, name: 'Ann', bot: false, prize: 3900, you: true },
			{ place: 2, name: 'RiverMind Easy 2', bot: true, prize: 0, you: false }
		];
		expect(placeLine(places[0])).toBe('1st Ann (you) · 3,900 chips');
		expect(placeLine(places[1])).toBe('2nd RiverMind Easy 2');
		expect(yourResult(info({ status: 'finished', places }))).toBe('You won 3,900 chips!');
		expect(yourResult(info({ places: [{ ...places[0], place: 3, prize: 0 }] }))).toBe(
			'You finished 3rd of 6.'
		);
		expect(yourResult(info())).toBeNull();
	});

	it('says where a multi-table tournament stands, and which table to follow', () => {
		const mtt = (over: Partial<TournamentInfo> = {}) =>
			info({ kind: 'mtt', field: 18, tables: 2, seats: 9, entrants: 18, left: 11, ...over });
		expect(statusLine(mtt())).toBe('Level 3 · 25/50 · 11 of 18 left at 2 tables');
		expect(statusLine(mtt({ tables: 1 }))).toBe('Level 3 · 25/50 · 11 of 18 left at 1 table');
		expect(statusLine(mtt({ status: 'registering', entrants: 4 }))).toBe(
			'Registering · 4 of 18 players'
		);
		expect(tournamentTag(mtt())).toBe('Level 3 · 2 tables');
		expect(tournamentTag(mtt({ status: 'registering', entrants: 4 }))).toBe('Tournament · 4/18');
		expect(TOURNAMENT_NOTE).toContain('Sit & Go and multi-table tournaments');
		expect(trophiesLine({ played: 3, wins: 1, cashes: 2, prizes: 3900, net: 2900 })).toBe(
			'Tournaments: 3 played, 1 win, 2 in the money, prizes less entries +2,900'
		);
		expect(fieldChoice(18, 9)).toBe('18 players · 2 tables of 9');
		expect(tableToFollow(mtt({ your_table: 'b' }), 'a')).toBe('b');
		expect(tableToFollow(mtt({ your_table: 'a' }), 'a')).toBeNull();
		expect(tableToFollow(mtt({ your_table: null }), 'a')).toBeNull();
		expect(canStart(mtt({ status: 'registering', host: true, entrants: 1 }))).toBe(true);
		expect(canStart(mtt({ status: 'registering', host: true, entrants: 1, fill: null }))).toBe(
			false
		);
		const summary = (over: Partial<TableSummary>) =>
			({ seated: false, free_seats: 5, ...over }) as TableSummary;
		expect(lobbyAction(summary({ tournament: mtt({ status: 'registering' }) }))).toBe('register');
		expect(lobbyAction(summary({ seated: true, tournament: mtt({ status: 'registering' }) }))).toBe(
			'registered'
		);
		expect(lobbyAction(summary({ seated: true, tournament: mtt({ your_table: 't' }) }))).toBe(
			'open'
		);
	});

	it('offers the host an early start, and the lobby the right button', () => {
		expect(canStart(info({ status: 'registering', host: true, entrants: 1 }))).toBe(true);
		expect(canStart(info({ status: 'registering', host: true, entrants: 1, fill: null }))).toBe(
			false
		);
		expect(canStart(info({ status: 'registering', host: false }))).toBe(false);
		const summary = (over: Partial<TableSummary>) =>
			({
				seated: false,
				free_seats: 2,
				tournament: info({ status: 'registering' }),
				...over
			}) as TableSummary;
		expect(lobbyAction(summary({}))).toBe('register');
		expect(lobbyAction(summary({ seated: true }))).toBe('open');
		expect(lobbyAction(summary({ tournament: info() }))).toBe('watch');
	});

	it('formats P16.1/P16.2 HUD badges, presets, countdowns, bounties and live table metrics', () => {
		expect(MTT_BOTS.has('lifelike')).toBe(true);
		expect(STRUCTURE_PRESETS.map((p) => p.id)).toEqual(['standard', 'turbo', 'hyper', 'shootout']);
		expect(structureLabel('standard')).toBe('Standard');
		expect(structureLabel('turbo')).toBe('Turbo');
		expect(structureLabel('hyper')).toBe('Hyper-Turbo');
		expect(structureLabel('shootout')).toBe('Heads-Up Shootout');
		expect(speedChoice(90)).toBe('Hyper-Turbo · 90-second levels');
		expect(recurrenceLabel('daily')).toBe('Daily');
		expect(recurrenceLabel('weekly')).toBe('Weekly');
		expect(recurrenceLabel('once')).toBe('One-time');
		expect(durationText(90)).toBe('90 s');
		expect(durationText(180)).toBe('3 min');
		expect(durationText(300)).toBe('5 min');
		expect(countdownText(0)).toBe('Starting now');
		expect(countdownText(45)).toBe('0:45');
		expect(countdownText(605)).toBe('10:05');
		expect(countdownText(7260)).toBe('2h 1m');
		expect(countdownText(90_000)).toBe('1d 1h');
		expect(bountyText(500)).toBe('KO 500');
		expect(bountyText(1250)).toBe('KO 1,250');

		// HUD status priority: On break > Hand-for-hand > Bubble > ITM.
		const baseDetail = {
			status: 'running' as const,
			on_break: false,
			hand_for_hand: false,
			bubble: false,
			paid_places: 3,
			remaining_count: 6,
			late_reg_open: false
		};
		expect(hudStatusBadge(baseDetail)).toBeNull();
		expect(hudStatusBadge({ ...baseDetail, remaining_count: 3 })).toEqual({
			label: 'ITM',
			kind: 'itm'
		});
		// ITM is suppressed while late registration is still open.
		expect(hudStatusBadge({ ...baseDetail, remaining_count: 3, late_reg_open: true })).toBeNull();
		expect(hudStatusBadge({ ...baseDetail, bubble: true })).toEqual({
			label: 'Bubble',
			kind: 'bubble'
		});
		expect(hudStatusBadge({ ...baseDetail, bubble: true, hand_for_hand: true })).toEqual({
			label: 'Hand-for-hand',
			kind: 'h4h'
		});
		expect(hudStatusBadge({ ...baseDetail, hand_for_hand: true, on_break: true })).toEqual({
			label: 'On break',
			kind: 'break'
		});

		// Live PKO seat bounty map filters strictly to the requested table.
		const detail = {
			pko: true,
			leaderboard: [
				{
					rank: 1,
					name: 'Alice',
					ref: 'a',
					bot: false,
					chips: 3000,
					chips_bb: 150,
					table_id: 't1',
					seat: 0,
					bounty: 750,
					bounties_won: 250,
					you: true
				},
				{
					rank: 2,
					name: 'Bot',
					ref: 'b',
					bot: true,
					chips: 1500,
					chips_bb: 75,
					table_id: 't2',
					seat: 1,
					bounty: 500,
					bounties_won: 0,
					you: false
				}
			]
		} as unknown as TournamentDetailResponse;
		const map = seatBountyMap(detail, 't1');
		expect(map.get(0)).toBe(750);
		expect(map.has(1)).toBe(false);

		// Immediate live table metrics fallback (avg stack + viewer rank).
		const metrics = liveTableMetrics(
			[{ stack: 1500, bet: 100 }, null, { stack: 3000, bet: 0 }, { stack: 900, bet: 0 }],
			0
		);
		expect(metrics).toEqual({ avgStack: 1833, rank: 2, count: 3 });
	});
});
