// Automated Leak Finder unit & HTTP API tests (P15.3).
import { afterEach, describe, expect, it } from 'vitest';
import type { ExtendedAnalyticsResponse } from './analytics.ts';
import { ALL_DRILL_IDS } from './drills.ts';
import { findLeaks, MAX_LEAKS, MIN_LEAK_SAMPLE_HANDS, type LeakFinderResponse } from './leaks.ts';
import { Player, TestServer } from './tables.testing.ts';

function sampleAnalytics(
	overrides: Partial<ExtendedAnalyticsResponse> = {},
	statsOverrides: Partial<ExtendedAnalyticsResponse['stats']> = {}
): ExtendedAnalyticsResponse {
	return {
		stats: {
			hands: 150,
			net: 0,
			bb_per_100: 2.5,
			vpip: 24,
			pfr: 20,
			practice_hands: 0,
			...statsOverrides
		},
		three_bet: 8.5,
		bb_won: 3.7,
		saw_flop: 32,
		wtsd: 28,
		wsd: 53,
		af: 2.4,
		streets: [],
		positions: [],
		hu_positions: [
			{ position: 'BTN', hands: 0, vpip: null, pfr: null, net: 0, bb_per_100: null },
			{ position: 'BB', hands: 0, vpip: null, pfr: null, net: 0, bb_per_100: null }
		],
		ring_positions: [],
		graph: [],
		biggest_pots: [],
		streaks: { current: 0, longest_won: 0, longest_lost: 0 },
		badges: [],
		all_in_ev_net: 0,
		all_in_ev_bb: 0,
		all_in_ev_bb_per_100: 2.5,
		showdown_net: 0,
		showdown_bb: 0,
		non_showdown_net: 0,
		non_showdown_bb: 0,
		cbet: 58,
		fold_to_cbet: 42,
		fold_to_three_bet: 50,
		four_bet: 10,
		steal: 40,
		fold_to_steal: 52,
		wwsf: 48,
		limp: 2,
		check_raise: 9,
		afq: 42,
		...overrides
	};
}

const servers: TestServer[] = [];
afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

describe('Automated Leak Finder (P15.3)', () => {
	it('requires a minimum sample size before reporting leaks', () => {
		const res = findLeaks(
			sampleAnalytics({}, { hands: MIN_LEAK_SAMPLE_HANDS - 1, vpip: 70, pfr: 5 })
		);
		expect(res.sufficient_sample).toBe(false);
		expect(res.hands_analyzed).toBe(MIN_LEAK_SAMPLE_HANDS - 1);
		expect(res.leaks).toEqual([]);
	});

	it('reports zero leaks for balanced winning baseline stats', () => {
		const res = findLeaks(sampleAnalytics());
		expect(res.sufficient_sample).toBe(true);
		expect(res.leaks).toEqual([]);
	});

	it('surfaces at most the top 3 leaks ordered by severity with valid 1-click drill IDs', () => {
		const leaky = sampleAnalytics(
			{
				fold_to_three_bet: 88,
				fold_to_cbet: 79,
				limp: 35,
				wwsf: 26,
				fold_to_steal: 84
			},
			{ vpip: 46, pfr: 10 }
		);
		const res = findLeaks(leaky);
		expect(res.sufficient_sample).toBe(true);
		expect(res.leaks).toHaveLength(MAX_LEAKS);
		expect(res.leaks[0].severity).toBe('high');
		for (const leak of res.leaks) {
			expect(leak.recommended_drills.length).toBeGreaterThan(0);
			for (const id of leak.recommended_drills) {
				expect(ALL_DRILL_IDS).toContain(id);
			}
		}
		// Severe leaks like passive VPIP-PFR gap, limping, or fold-to-3-bet should surface
		const ids = res.leaks.map((l) => l.id);
		expect(ids).toContain('vpip_pfr_gap');
	});

	it('serves GET /api/analytics/leaks over HTTP and respects query filters', async () => {
		const server = await new TestServer({ seed: 7 }).start();
		servers.push(server);
		const player = await Player.create(server);

		const res = await player.json<LeakFinderResponse>(
			'GET',
			'/api/analytics/leaks?window=7d&size=6max&opponents=all'
		);
		expect(res.sufficient_sample).toBe(false);
		expect(res.hands_analyzed).toBe(0);
		expect(res.min_sample_hands).toBe(MIN_LEAK_SAMPLE_HANDS);
		expect(res.leaks).toEqual([]);

		// Invalid query parameter rejected cleanly with 400
		expect((await player.request('GET', '/api/analytics/leaks?window=bad')).status).toBe(400);
	});
});
