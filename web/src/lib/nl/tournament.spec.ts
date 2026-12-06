// The tournament words (P11.6), the same sentences as TournamentWordsTests.swift.
import { describe, expect, it } from 'vitest';
import type { TableSummary, TournamentInfo } from '../protocol-v2.ts';
import {
	canStart,
	clockText,
	fieldChoice,
	lobbyAction,
	nextLevelLine,
	ordinal,
	placeLine,
	prizeLine,
	speedChoice,
	statusLine,
	tableToFollow,
	TOURNAMENT_NOTE,
	tournamentTag,
	trophiesLine,
	yourResult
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
});
