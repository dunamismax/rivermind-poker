// Unit tests for Hand History Studio helpers & upgraded Hand Replay calculations (P15.1).
import { describe, expect, it } from 'vitest';
import type { CoachAdvice, HandDetail } from '../protocol-v2.ts';
import {
	deleteHandBookmark,
	fetchHandExport,
	fetchHands,
	fetchHandsBatchExport,
	saveHandBookmark
} from './api.ts';
import {
	activeFilterCount,
	activeJumpStage,
	BOOKMARK_MAX_TAGS,
	coachOverviewItems,
	emptyHandFilters,
	exportFilename,
	filterDateError,
	handFilterParams,
	heroDecisionSteps,
	liveSeatStack,
	localDateToEpoch,
	nextDecisionStep,
	parseStartingStacks,
	stepIndexByAction,
	stepSpr,
	streetJumpTargets,
	toggleBookmarkTag
} from './hand-studio.ts';
import { buildReplay } from './replay.ts';

function sampleHandDetail(overrides?: Partial<HandDetail>): HandDetail {
	return {
		hand: {
			hand_id: '42',
			table_id: 't1',
			table_name: 'Emerald 50/100',
			hand_no: 7,
			at: 1733500000,
			seat: 0,
			seat_count: 2,
			small_blind: 50,
			big_blind: 100,
			cards: [
				{ rank: 14, suit: 'spades' },
				{ rank: 13, suit: 'spades' }
			],
			board: [
				{ rank: 14, suit: 'hearts' },
				{ rank: 10, suit: 'clubs' },
				{ rank: 2, suit: 'diamonds' },
				{ rank: 7, suit: 'spades' },
				{ rank: 3, suit: 'clubs' }
			],
			pot: 1200,
			net: 600,
			showdown: true,
			practice: false
		},
		button: 0,
		seats: [
			{
				seat: 0,
				name: 'Alice',
				kind: 'human',
				bot: null,
				you: true,
				cards: [
					{ rank: 14, suit: 'spades' },
					{ rank: 13, suit: 'spades' }
				],
				shown: true,
				net: 600
			},
			{
				seat: 1,
				name: 'RiverMind Hard',
				kind: 'bot',
				bot: 'hard',
				you: false,
				cards: [
					{ rank: 12, suit: 'hearts' },
					{ rank: 12, suit: 'clubs' }
				],
				shown: true,
				net: -600
			}
		],
		posts: [
			{ seat: 0, kind: 'small_blind', amount: 50, all_in: false },
			{ seat: 1, kind: 'big_blind', amount: 100, all_in: false }
		],
		actions: [
			{ seat: 0, street: 'pre-flop', action: 'raise', to: 300, added: 250, all_in: false },
			{ seat: 1, street: 'pre-flop', action: 'call', to: 300, added: 200, all_in: false },
			{ seat: 1, street: 'flop', action: 'check', to: 0, added: 0, all_in: false },
			{ seat: 0, street: 'flop', action: 'bet', to: 300, added: 300, all_in: false },
			{ seat: 1, street: 'flop', action: 'call', to: 300, added: 300, all_in: false },
			{ seat: 1, street: 'turn', action: 'check', to: 0, added: 0, all_in: false },
			{ seat: 0, street: 'turn', action: 'check', to: 0, added: 0, all_in: false },
			{ seat: 1, street: 'river', action: 'check', to: 0, added: 0, all_in: false },
			{ seat: 0, street: 'river', action: 'check', to: 0, added: 0, all_in: false }
		],
		pots: [{ amount: 1200, eligible: [0, 1], winners: [0], shares: [1200] }],
		uncalled: null,
		text: [
			"RiverMind Poker · No-limit hold'em · 2 seats · Blinds 50/100",
			'Button Alice · Small blind Alice · Big blind RiverMind Hard',
			'Alice: 10,000 chips',
			'RiverMind Hard: 8,000 chips',
			'Alice posts the small blind 50',
			'RiverMind Hard posts the big blind 100',
			'*** Hole cards ***'
		].join('\n'),
		...overrides
	};
}

describe('handFilterParams and filter helpers', () => {
	it('serializes all active filters cleanly and omits empty ones', () => {
		const filters = {
			...emptyHandFilters(),
			kind: 'cash' as const,
			stakes: '50/100',
			seats: '6',
			result: 'big' as const,
			showdown: 'true' as const,
			position: 'BTN' as const,
			opponent: 'Hard',
			fromDate: '2026-12-01',
			toDate: '2026-12-06',
			bookmarked: 'true' as const,
			tag: 'Cooler'
		};
		expect(activeFilterCount(filters)).toBe(11);
		expect(filterDateError(filters)).toBeNull();

		const params = handFilterParams(filters, { limit: 20, before: '99' });
		expect(params.get('limit')).toBe('20');
		expect(params.get('before')).toBe('99');
		expect(params.get('kind')).toBe('cash');
		expect(params.get('stakes')).toBe('50/100');
		expect(params.get('seats')).toBe('6');
		expect(params.get('result')).toBe('big');
		expect(params.get('showdown')).toBe('true');
		expect(params.get('position')).toBe('BTN');
		expect(params.get('opponent')).toBe('Hard');
		expect(params.get('bookmarked')).toBe('true');
		expect(params.get('tag')).toBe('Cooler');
		expect(params.get('from')).toBe(String(localDateToEpoch('2026-12-01', false)));
		expect(params.get('to')).toBe(String(localDateToEpoch('2026-12-06', true)));
	});

	it('detects reversed date ranges', () => {
		expect(
			filterDateError({
				...emptyHandFilters(),
				fromDate: '2026-12-10',
				toDate: '2026-12-01'
			})
		).toBe('Start date must not be after end date.');
		expect(localDateToEpoch('2026-02-31', false)).toBeNull();
	});

	it('toggles bookmark tags case-insensitively and respects tag cap', () => {
		let tags = toggleBookmarkTag([], 'Bluff');
		expect(tags).toEqual(['Bluff']);
		tags = toggleBookmarkTag(tags, 'bluff');
		expect(tags).toEqual([]);
		for (let i = 0; i < BOOKMARK_MAX_TAGS + 3; i++) {
			tags = toggleBookmarkTag(tags, `Tag${i}`);
		}
		expect(tags).toHaveLength(BOOKMARK_MAX_TAGS);
	});

	it('builds personal export filenames', () => {
		expect(exportFilename('pokerstars', '42')).toBe('rivermind-hand-42.txt');
		expect(exportFilename('phh', '42')).toBe('rivermind-hand-42.phh');
		expect(exportFilename('json', '42')).toBe('rivermind-hand-42.json');
		expect(exportFilename('phh', null)).toBe('rivermind-hands.phhs');
	});
});

describe('parseStartingStacks, live stacks and SPR', () => {
	it('parses starting stacks from hand history text and computes live stacks & SPR at each street', () => {
		const detail = sampleHandDetail();
		const steps = buildReplay(detail);
		const starts = parseStartingStacks(detail);

		expect(starts.get(0)).toBe(10000);
		expect(starts.get(1)).toBe(8000);

		// Step 0: posts (Alice 50, Hard 100 -> pot 150, stacks 9950 vs 7900, eff 7900).
		expect(liveSeatStack(steps[0], 0, starts)).toBe(9950);
		expect(liveSeatStack(steps[0], 1, starts)).toBe(7900);
		const preSpr = stepSpr(steps[0], starts);
		expect(preSpr?.effectiveStack).toBe(7900);
		expect(preSpr?.pot).toBe(150);
		expect(preSpr?.label).toBe('52.7');

		// Flop deal step: after 300/300 preflop (pot 600, stacks 9700 vs 7700, eff 7700 -> 12.8).
		const targets = streetJumpTargets(steps);
		const flopIdx = targets.find((t) => t.id === 'flop')!.stepIndex!;
		const flopSpr = stepSpr(steps[flopIdx], starts);
		expect(flopSpr?.pot).toBe(600);
		expect(flopSpr?.effectiveStack).toBe(7700);
		expect(flopSpr?.label).toBe('12.8');

		// Turn deal step: after 300/300 flop (pot 1200, stacks 9400 vs 7400, eff 7400 -> 6.2).
		const turnIdx = targets.find((t) => t.id === 'turn')!.stepIndex!;
		const turnSpr = stepSpr(steps[turnIdx], starts);
		expect(turnSpr?.pot).toBe(1200);
		expect(turnSpr?.effectiveStack).toBe(7400);
		expect(turnSpr?.label).toBe('6.2');

		// Result step: SPR is null, final stacks reflect net.
		const last = steps.at(-1)!;
		expect(stepSpr(last, starts)).toBeNull();
		expect(liveSeatStack(last, 0, starts)).toBe(10600);
		expect(liveSeatStack(last, 1, starts)).toBe(7400);
	});

	it('uses hero effective stack in multiway pots and falls back to second-largest when hero folds', () => {
		const detail = sampleHandDetail({
			hand: {
				...sampleHandDetail().hand,
				seat_count: 3,
				board: [
					{ rank: 14, suit: 'hearts' },
					{ rank: 10, suit: 'clubs' },
					{ rank: 2, suit: 'diamonds' }
				]
			},
			seats: [
				{
					seat: 0,
					name: 'Alice',
					kind: 'human',
					bot: null,
					you: true,
					cards: [
						{ rank: 14, suit: 'spades' },
						{ rank: 13, suit: 'spades' }
					],
					shown: false,
					net: -100
				},
				{
					seat: 1,
					name: 'Bob',
					kind: 'human',
					bot: null,
					you: false,
					cards: null,
					shown: false,
					net: 200
				},
				{
					seat: 2,
					name: 'Cy',
					kind: 'human',
					bot: null,
					you: false,
					cards: null,
					shown: false,
					net: -100
				}
			],
			posts: [
				{ seat: 1, kind: 'small_blind', amount: 50, all_in: false },
				{ seat: 2, kind: 'big_blind', amount: 100, all_in: false }
			],
			actions: [
				{ seat: 0, street: 'pre-flop', action: 'call', to: 100, added: 100, all_in: false },
				{ seat: 1, street: 'pre-flop', action: 'call', to: 100, added: 50, all_in: false },
				{ seat: 2, street: 'pre-flop', action: 'check', to: 100, added: 0, all_in: false },
				{ seat: 1, street: 'flop', action: 'bet', to: 100, added: 100, all_in: false },
				{ seat: 2, street: 'flop', action: 'call', to: 100, added: 100, all_in: false },
				{ seat: 0, street: 'flop', action: 'fold', to: 0, added: 0, all_in: false }
			],
			text: [
				"RiverMind Poker · No-limit hold'em · 3 seats · Blinds 50/100",
				'Button Alice · Small blind Bob · Big blind Cy',
				'Alice: 1,000 chips',
				'Bob: 5,000 chips',
				'Cy: 2,500 chips',
				'*** Hole cards ***'
			].join('\n')
		});
		const steps = buildReplay(detail);
		const starts = parseStartingStacks(detail);
		const flopIdx = streetJumpTargets(steps).find((t) => t.id === 'flop')!.stepIndex!;
		// On flop deal: Alice (hero) has 900, Bob 4900, Cy 2400 -> hero eff stack = min(900, 4900) = 900, pot = 300 -> SPR 3.0.
		expect(stepSpr(steps[flopIdx], starts)?.effectiveStack).toBe(900);
		expect(stepSpr(steps[flopIdx], starts)?.label).toBe('3.0');
		// After Alice folds on flop: Bob has 4800, Cy has 2300 -> eff stack = 2300, pot = 500 -> SPR 4.6.
		const foldIdx = steps.findIndex(
			(s) => s.kind === 'action' && s.acting === 0 && s.street === 'flop'
		);
		expect(stepSpr(steps[foldIdx], starts)?.effectiveStack).toBe(2300);
		expect(stepSpr(steps[foldIdx], starts)?.label).toBe('4.6');
	});
});

describe('street jumps, next hero decision and Coach verdict overview', () => {
	it('computes street jump targets and disables unreached streets', () => {
		const full = buildReplay(sampleHandDetail());
		const targets = streetJumpTargets(full);
		expect(targets.map((t) => [t.id, t.stepIndex !== null])).toEqual([
			['pre', true],
			['flop', true],
			['turn', true],
			['river', true],
			['showdown', true]
		]);
		expect(activeJumpStage(full[0])).toBe('pre');
		expect(activeJumpStage(full[targets[1].stepIndex!])).toBe('flop');
		expect(activeJumpStage(full[targets[4].stepIndex!])).toBe('showdown');
		expect(activeJumpStage(full.at(-1)!)).toBeNull();

		const preflopFold = buildReplay(
			sampleHandDetail({
				hand: { ...sampleHandDetail().hand, board: [], showdown: false },
				actions: [{ seat: 0, street: 'pre-flop', action: 'fold', to: 0, added: 0, all_in: false }]
			})
		);
		expect(streetJumpTargets(preflopFold).map((t) => [t.id, t.stepIndex !== null])).toEqual([
			['pre', true],
			['flop', false],
			['turn', false],
			['river', false],
			['showdown', false]
		]);
	});

	it('steps through hero decisions and wraps cleanly from Result', () => {
		const steps = buildReplay(sampleHandDetail());
		const decisions = heroDecisionSteps(steps, 0);
		expect(decisions.length).toBe(4);
		// Starting on Result (last step) jumps to first hero decision.
		expect(nextDecisionStep(steps, steps.length - 1, 0)).toBe(decisions[0]);
		expect(nextDecisionStep(steps, decisions[0], 0)).toBe(decisions[1]);
		expect(nextDecisionStep(steps, decisions[3], 0)).toBe(decisions[0]);
		expect(nextDecisionStep(steps, 0, null)).toBeNull();
	});

	it('maps CoachAdvice verdicts to their exact replay step indices', () => {
		const steps = buildReplay(sampleHandDetail());
		const byAction = stepIndexByAction(steps);
		const advice: CoachAdvice[] = [
			{
				action_index: 0,
				street: 'pre-flop',
				position: 'Button (SB)',
				effective_bb: 80,
				pot: 150,
				to_call: 50,
				pot_odds_pct: 25,
				equity_pct: null,
				hand_label: 'AKs',
				principles: [],
				bot: null,
				verdict: {
					action: 'raise',
					amount: 300,
					label: 'Raise to 300',
					rating: 'solid',
					chosen_probability: 0.85,
					summary: 'Standard open.'
				}
			},
			{
				action_index: 3,
				street: 'flop',
				position: 'Button (SB)',
				effective_bb: 77,
				pot: 600,
				to_call: 0,
				pot_odds_pct: null,
				equity_pct: 84,
				hand_label: 'Top pair',
				principles: [],
				bot: null,
				verdict: {
					action: 'bet',
					amount: 300,
					label: 'Bet 300',
					rating: 'mixed',
					chosen_probability: 0.4,
					summary: 'Mixed c-bet.'
				}
			},
			{
				action_index: 8,
				street: 'river',
				position: 'Button (SB)',
				effective_bb: 74,
				pot: 1200,
				to_call: 0,
				pot_odds_pct: null,
				equity_pct: 80,
				hand_label: 'Top pair',
				principles: [],
				bot: null,
				verdict: {
					action: 'check',
					amount: null,
					label: 'Check',
					rating: 'unusual',
					chosen_probability: 0.05,
					summary: 'Missed thin value.'
				}
			}
		];
		const items = coachOverviewItems(steps, advice);
		expect(items).toEqual([
			{
				actionIndex: 0,
				stepIndex: byAction.get(0)!,
				street: 'pre-flop',
				streetLabel: 'Pre',
				rating: 'solid',
				ratingLabel: 'Solid',
				actionLabel: 'Raise to 300'
			},
			{
				actionIndex: 3,
				stepIndex: byAction.get(3)!,
				street: 'flop',
				streetLabel: 'Flop',
				rating: 'mixed',
				ratingLabel: 'Mixed',
				actionLabel: 'Bet 300'
			},
			{
				actionIndex: 8,
				stepIndex: byAction.get(8)!,
				street: 'river',
				streetLabel: 'River',
				rating: 'unusual',
				ratingLabel: 'Unusual',
				actionLabel: 'Check'
			}
		]);
	});
});

describe('API client helpers for P15.1 filters, bookmarks and exports', () => {
	it('sends filter query params, bookmark CRUD, and export endpoints accurately', async () => {
		const calls: { url: string; method: string; body?: string }[] = [];
		const fetcher = (async (input: RequestInfo | URL, init?: RequestInit) => {
			const url = String(input);
			const method = init?.method ?? 'GET';
			calls.push({ url, method, body: typeof init?.body === 'string' ? init.body : undefined });
			if (url.startsWith('/api/hands?')) {
				return new Response(JSON.stringify({ hands: [], more: false }), {
					headers: { 'content-type': 'application/json' }
				});
			}
			if (url.endsWith('/bookmark') && method === 'POST') {
				return new Response(
					JSON.stringify({ hand_id: '42', tags: ['Review'], note: 'Study', updated_at: 100 }),
					{ headers: { 'content-type': 'application/json' } }
				);
			}
			if (url.endsWith('/bookmark') && method === 'DELETE') {
				return new Response(null, { status: 204 });
			}
			if (url.includes('/export?')) {
				return new Response('PokerStars Hand #42', {
					headers: {
						'content-type': 'text/plain; charset=utf-8',
						'content-disposition': 'attachment; filename="rivermind-hand-42.txt"'
					}
				});
			}
			throw new Error(`unexpected ${method} ${url}`);
		}) as typeof fetch;

		await fetchHands(null, fetcher, { kind: 'cash', result: 'won', bookmarked: 'true' });
		expect(calls[0].url).toBe('/api/hands?limit=20&kind=cash&result=won&bookmarked=true');

		const saved = await saveHandBookmark('42', ['Review'], 'Study', fetcher);
		expect(saved.tags).toEqual(['Review']);
		expect(calls[1]).toEqual({
			url: '/api/hands/42/bookmark',
			method: 'POST',
			body: JSON.stringify({ tags: ['Review'], note: 'Study' })
		});

		await deleteHandBookmark('42', fetcher);
		expect(calls[2]).toEqual({ url: '/api/hands/42/bookmark', method: 'DELETE', body: undefined });

		const single = await fetchHandExport('42', 'pokerstars', fetcher);
		expect(single.filename).toBe('rivermind-hand-42.txt');
		expect(single.text).toBe('PokerStars Hand #42');

		const batch = await fetchHandsBatchExport('phh', { kind: 'practice' }, fetcher, 100);
		expect(calls[4].url).toBe('/api/hands/export?format=phh&limit=100&kind=practice');
		expect(batch.text).toBe('PokerStars Hand #42');
	});
});
