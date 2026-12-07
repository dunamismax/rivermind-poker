import { describe, expect, it } from 'vitest';
import {
	analyticsFilterParams,
	defaultAnalyticsFilters,
	evSummaryLines,
	extendedStreetRows,
	hasActiveAnalyticsFilter,
	leakLines,
	positionRowsFrom,
	tournamentHistoryRow,
	type ExtendedAnalyticsResponse,
	type ExtendedGraphPoint
} from './deep-analytics.ts';
import {
	GRAPH_SERIES,
	graphShape,
	hasMultiSeriesData,
	multiGraphShape,
	multiPointText,
	nearestPoint,
	pointText
} from './graph.ts';

function sampleAnalytics(): ExtendedAnalyticsResponse {
	return {
		stats: {
			hands: 120,
			net: 1450,
			vpip: 26.7,
			pfr: 21.7,
			bb_per_100: 12.1,
			practice_hands: 5
		},
		bb_won: 14.5,
		three_bet: 9.5,
		saw_flop: 32.5,
		wtsd: 28.2,
		wsd: 54.5,
		af: 2.35,
		positions: [
			{ position: 'EP', hands: 20, vpip: 15, pfr: 15, net: 200, bb_per_100: 10 },
			{ position: 'MP', hands: 20, vpip: 20, pfr: 15, net: -100, bb_per_100: -5 },
			{ position: 'CO', hands: 20, vpip: 25, pfr: 20, net: 300, bb_per_100: 15 },
			{ position: 'BTN', hands: 20, vpip: 40, pfr: 35, net: 650, bb_per_100: 32.5 },
			{ position: 'SB', hands: 20, vpip: 30, pfr: 25, net: -100, bb_per_100: -5 },
			{ position: 'BB', hands: 20, vpip: 30, pfr: 20, net: 500, bb_per_100: 25 }
		],
		hu_positions: [
			{ position: 'BTN', hands: 12, vpip: 75, pfr: 66.7, net: 400, bb_per_100: 33.3 },
			{ position: 'BB', hands: 12, vpip: 58.3, pfr: 25, net: -150, bb_per_100: -12.5 }
		],
		ring_positions: [
			{ position: 'EP', hands: 16, vpip: 12.5, pfr: 12.5, net: 200, bb_per_100: 12.5 },
			{ position: 'MP', hands: 16, vpip: 18.8, pfr: 12.5, net: -100, bb_per_100: -6.3 },
			{ position: 'CO', hands: 16, vpip: 25, pfr: 18.8, net: 300, bb_per_100: 18.8 },
			{ position: 'BTN', hands: 16, vpip: 37.5, pfr: 31.3, net: 250, bb_per_100: 15.6 },
			{ position: 'SB', hands: 16, vpip: 25, pfr: 18.8, net: -100, bb_per_100: -6.3 },
			{ position: 'BB', hands: 16, vpip: 25, pfr: 12.5, net: 650, bb_per_100: 40.6 }
		],
		streets: [
			{ street: 'flop', seen: 39, bets: 20, calls: 10, folds: 9, af: 2.0, afq: 51.3 },
			{ street: 'turn', seen: 20, bets: 12, calls: 4, folds: 4, af: 3.0, afq: 60.0 },
			{ street: 'river', seen: 12, bets: 6, calls: 3, folds: 3, af: 2.0, afq: 50.0 }
		],
		biggest_pots: [],
		streaks: { longest_won: 4, longest_lost: 3, current: 2 },
		badges: [],
		graph: [
			{
				hand: 0,
				net: 0,
				bb: 0,
				ev_net: 0,
				ev_bb: 0,
				showdown_net: 0,
				showdown_bb: 0,
				non_showdown_net: 0,
				non_showdown_bb: 0
			},
			{
				hand: 60,
				net: 500,
				bb: 5,
				ev_net: 820.5,
				ev_bb: 8.2,
				showdown_net: 700,
				showdown_bb: 7,
				non_showdown_net: -200,
				non_showdown_bb: -2
			},
			{
				hand: 120,
				net: 1450,
				bb: 14.5,
				ev_net: 1180,
				ev_bb: 11.8,
				showdown_net: 1700,
				showdown_bb: 17,
				non_showdown_net: -250,
				non_showdown_bb: -2.5
			}
		],
		all_in_ev_net: 1180,
		all_in_ev_bb: 11.8,
		all_in_ev_bb_per_100: 9.8,
		showdown_net: 1700,
		showdown_bb: 17,
		non_showdown_net: -250,
		non_showdown_bb: -2.5,
		cbet: 66.7,
		fold_to_cbet: 41.2,
		fold_to_three_bet: 50.0,
		four_bet: 14.3,
		steal: 38.5,
		fold_to_steal: 62.5,
		wwsf: 48.7,
		limp: 4.2,
		check_raise: 11.1,
		afq: 53.5
	};
}

describe('deep analytics helpers (P15.2)', () => {
	it('builds clean query parameters only for non-default filters', () => {
		const defaults = defaultAnalyticsFilters();
		expect(hasActiveAnalyticsFilter(defaults)).toBe(false);
		expect(analyticsFilterParams(defaults).toString()).toBe('');

		const active = {
			window: '7d' as const,
			stakes: '50/100',
			size: 'hu' as const,
			opponents: 'humans' as const
		};
		expect(hasActiveAnalyticsFilter(active)).toBe(true);
		const params = analyticsFilterParams(active);
		expect(params.get('window')).toBe('7d');
		expect(params.get('stakes')).toBe('50/100');
		expect(params.get('size')).toBe('hu');
		expect(params.get('opponents')).toBe('humans');
	});

	it('formats EV/showdown/non-showdown summaries and all 10 expanded leak metrics', () => {
		const a = sampleAnalytics();
		const ev = evSummaryLines(a);
		expect(ev.map((e) => [e.key, e.value])).toEqual([
			['all_in_ev', '+1,180'],
			['ev_bb_per_100', '+9.8'],
			['showdown_net', '+1,700'],
			['non_showdown_net', '-250']
		]);

		const leaks = leakLines(a);
		expect(leaks).toHaveLength(10);
		expect(leaks.map((l) => [l.key, l.value])).toEqual([
			['cbet', '66.7%'],
			['fold_to_cbet', '41.2%'],
			['fold_to_three_bet', '50.0%'],
			['four_bet', '14.3%'],
			['steal', '38.5%'],
			['fold_to_steal', '62.5%'],
			['wwsf', '48.7%'],
			['limp', '4.2%'],
			['check_raise', '11.1%'],
			['afq', '53.5%']
		]);

		const emptyLeaks = leakLines({ ...a, cbet: null, afq: null });
		expect(emptyLeaks.find((l) => l.key === 'cbet')?.value).toBe('–');
		expect(emptyLeaks.find((l) => l.key === 'afq')?.value).toBe('–');
	});

	it('splits HU vs 6/9-max position rows and formats street AFq + tournament rows', () => {
		const a = sampleAnalytics();
		const hu = positionRowsFrom(a.hu_positions!, true);
		expect(hu.map((r) => r.name)).toEqual(['Button (SB)', 'Big blind']);
		const ring = positionRowsFrom(a.ring_positions!, false);
		expect(ring.map((r) => r.name)).toEqual([
			'Early',
			'Middle',
			'Cutoff',
			'Button',
			'Small blind',
			'Big blind'
		]);

		const streets = extendedStreetRows(a);
		expect(streets.map((s) => [s.name, s.af, s.afq])).toEqual([
			['Flop', '2.00', '51.3%'],
			['Turn', '3.00', '60.0%'],
			['River', '2.00', '50.0%']
		]);

		const row = tournamentHistoryRow({
			table_id: 'sng-1',
			place: 1,
			entrants: 6,
			buy_in: 500,
			prize: 1950,
			at: 1733500000
		});
		expect(row.placeLabel).toBe('1st of 6');
		expect(row.buyInLabel).toBe('500');
		expect(row.prizeLabel).toBe('1,950');
		expect(row.netLabel).toBe('+1,450');
		expect(row.won).toBe(true);
		expect(row.cashed).toBe(true);

		const freeBust = tournamentHistoryRow({
			table_id: 'sng-2',
			place: 4,
			entrants: 6,
			buy_in: 0,
			prize: 0,
			at: 1733500000
		});
		expect(freeBust.buyInLabel).toBe('Free');
		expect(freeBust.prizeLabel).toBe('–');
		expect(freeBust.netLabel).toBe('0');
	});
});

describe('multi-series bankroll graph geometry (P15.2)', () => {
	const points: ExtendedGraphPoint[] = sampleAnalytics().graph;

	it('preserves base graphShape and pointText compatibility', () => {
		const single = graphShape(points, 'net');
		expect(single.line.startsWith('M')).toBe(true);
		expect(single.area.endsWith('Z')).toBe(true);
		expect(pointText(points[0], 'bb')).toBe('After 0 hands: 0 big blinds');
		expect(multiPointText(points[0], 'bb', GRAPH_SERIES)).toContain('After 0 hands: 0 big blinds');
	});

	it('computes shared Y bounds across active series and rescales when toggled', () => {
		expect(hasMultiSeriesData(points)).toBe(true);
		expect(hasMultiSeriesData([{ hand: 0, net: 0, bb: 0 }])).toBe(false);

		const all = multiGraphShape(points, 'net', GRAPH_SERIES);
		for (const id of GRAPH_SERIES) {
			expect(all.curves[id].line.startsWith('M')).toBe(true);
			expect(all.curves[id].places).toHaveLength(3);
		}
		// Nearest point resolves start, middle and end cleanly.
		expect(nearestPoint(all, 0)).toBe(0);
		expect(nearestPoint(all, 1)).toBe(2);

		// When only non_showdown (-250..0) is active, zero line sits near the top of the plot.
		const nsdOnly = multiGraphShape(points, 'net', ['non_showdown']);
		expect(nsdOnly.zero).toBeLessThan(all.zero);
	});
});
