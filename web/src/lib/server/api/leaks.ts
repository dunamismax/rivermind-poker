/**
 * Automated Leak Finder (P15.3): inspects a player's P15.2 expanded leak metrics
 * against winning cash-game baselines and returns up to the top 3 concrete leaks
 * with severity, plain-English explanation, and 1-click recommended drill IDs.
 */
import type { ExtendedAnalyticsResponse } from './analytics.ts';
import type { DrillId } from './drills.ts';

export type LeakSeverity = 'high' | 'medium' | 'low';

export interface DetectedLeak {
	id: string;
	metric: string;
	title: string;
	severity: LeakSeverity;
	observed: number;
	baseline_min: number;
	baseline_max: number;
	unit: '%' | 'ratio';
	explanation: string;
	recommended_drills: DrillId[];
}

export interface LeakFinderResponse {
	hands_analyzed: number;
	min_sample_hands: number;
	sufficient_sample: boolean;
	leaks: DetectedLeak[];
}

/** Minimum competitive hands before reporting automated statistical leaks. */
export const MIN_LEAK_SAMPLE_HANDS = 20;
/** Maximum leaks returned so the player gets a focused, actionable study plan. */
export const MAX_LEAKS = 3;

interface CandidateLeak extends DetectedLeak {
	score: number;
}

function severityOf(score: number): LeakSeverity {
	if (score >= 2.0) return 'high';
	if (score >= 1.2) return 'medium';
	return 'low';
}

function round1(n: number): number {
	return Math.round(n * 10) / 10;
}

/**
 * Inspect `analytics` against winning baselines (honestly adapting VPIP/PFR baselines
 * when the sample is predominantly heads-up vs ring) and return up to top 3 leaks.
 */
export function findLeaks(analytics: ExtendedAnalyticsResponse): LeakFinderResponse {
	const hands = analytics.stats.hands;
	if (hands < MIN_LEAK_SAMPLE_HANDS) {
		return {
			hands_analyzed: hands,
			min_sample_hands: MIN_LEAK_SAMPLE_HANDS,
			sufficient_sample: false,
			leaks: []
		};
	}

	const huHands = analytics.hu_positions.reduce((sum, p) => sum + p.hands, 0);
	const mostlyHu = huHands > hands * 0.6;
	const candidates: CandidateLeak[] = [];

	const add = (
		id: string,
		metric: string,
		title: string,
		observed: number,
		baselineMin: number,
		baselineMax: number,
		deviation: number,
		scale: number,
		explanation: string,
		recommendedDrills: DrillId[]
	) => {
		const score = deviation / Math.max(1, scale);
		if (score <= 0) return;
		candidates.push({
			id,
			metric,
			title,
			severity: severityOf(score),
			observed: round1(observed),
			baseline_min: baselineMin,
			baseline_max: baselineMax,
			unit: '%',
			explanation,
			recommended_drills: recommendedDrills,
			score
		});
	};

	const { vpip, pfr } = analytics.stats;

	// 1. VPIP / PFR gap (too much cold-calling / limping preflop)
	if (vpip !== null && pfr !== null) {
		const gap = vpip - pfr;
		const maxGap = mostlyHu ? 16 : 9;
		if (gap > maxGap) {
			add(
				'vpip_pfr_gap',
				'vpip_pfr_gap',
				'Passive preflop calling gap',
				gap,
				2,
				maxGap,
				gap - maxGap,
				5,
				`Your VPIP (${vpip}%) exceeds your PFR (${pfr}%) by ${round1(gap)} points. Calling and limping too often lets opponents realize equity cheaply — enter pots with raises more frequently.`,
				['preflop_open', 'squeeze_spot']
			);
		}

		// Too loose overall
		const vpipMax = mostlyHu ? 78 : 32;
		const vpipMin = mostlyHu ? 48 : 17;
		if (vpip > vpipMax) {
			add(
				'vpip_too_loose',
				'vpip',
				'Playing too many starting hands',
				vpip,
				vpipMin,
				vpipMax,
				vpip - vpipMax,
				8,
				`Your VPIP is ${vpip}% (baseline ${vpipMin}–${vpipMax}%). Entering too many weak hands out of position creates dominated postflop spots.`,
				['preflop_open', 'bb_defense']
			);
		} else if (vpip < vpipMin) {
			add(
				'vpip_too_tight',
				'vpip',
				'Playing overly tight preflop',
				vpip,
				vpipMin,
				vpipMax,
				vpipMin - vpip,
				7,
				`Your VPIP is ${vpip}% (baseline ${vpipMin}–${vpipMax}%). You are folding profitable late-position opens and Big Blind defends.`,
				['preflop_open', 'bb_defense']
			);
		}
	}

	// 2. High open-limp frequency
	if (analytics.limp !== null && analytics.limp > 12) {
		add(
			'limp_too_high',
			'limp',
			'Open-limping too frequently',
			analytics.limp,
			0,
			8,
			analytics.limp - 8,
			8,
			`You open-limp ${analytics.limp}% of the time (target ≤8%). Raising first in builds fold equity and takes initiative instead of inviting cheap multiway flops.`,
			['preflop_open']
		);
	}

	// 3. Fold-to-3-bet too high or too low
	if (analytics.fold_to_three_bet !== null) {
		if (analytics.fold_to_three_bet > 65) {
			add(
				'fold_to_3bet_high',
				'fold_to_three_bet',
				'Over-folding against 3-bets',
				analytics.fold_to_three_bet,
				42,
				58,
				analytics.fold_to_three_bet - 58,
				10,
				`You fold to ${analytics.fold_to_three_bet}% of 3-bets (baseline 42–58%). Aggressive opponents can profitably 3-bet you light until you defend more suited broadways, pairs and 4-bets.`,
				['facing_3bet']
			);
		} else if (analytics.fold_to_three_bet < 30) {
			add(
				'fold_to_3bet_low',
				'fold_to_three_bet',
				'Calling too wide against 3-bets',
				analytics.fold_to_three_bet,
				42,
				58,
				42 - analytics.fold_to_three_bet,
				12,
				`You fold to only ${analytics.fold_to_three_bet}% of 3-bets (baseline 42–58%). Continuing with weak offsuit hands puts you in dominated bloated pots.`,
				['facing_3bet']
			);
		}
	}

	// 4. Low 3-betting aggression
	if (analytics.three_bet !== null && analytics.three_bet < (mostlyHu ? 8 : 4.5)) {
		const min3b = mostlyHu ? 10 : 6;
		const max3b = mostlyHu ? 18 : 11;
		add(
			'three_bet_low',
			'three_bet',
			'Under-3-betting preflop',
			analytics.three_bet,
			min3b,
			max3b,
			min3b - analytics.three_bet,
			3,
			`Your 3-bet rate is ${analytics.three_bet}% (baseline ${min3b}–${max3b}%). Adding value 3-bets and suited-blocker squeezes wins more uncontested pots.`,
			['squeeze_spot', 'bb_defense']
		);
	}

	// 5. Over-folding blinds to steals
	if (analytics.fold_to_steal !== null && analytics.fold_to_steal > 70) {
		add(
			'fold_to_steal_high',
			'fold_to_steal',
			'Surrendering blinds too easily vs steals',
			analytics.fold_to_steal,
			45,
			62,
			analytics.fold_to_steal - 62,
			10,
			`You fold ${analytics.fold_to_steal}% of the time facing late-position steals (baseline 45–62%). Defending the Big Blind with good pot odds stops opponents from printing chips on the Button.`,
			['bb_defense']
		);
	}

	// 6. Missing late-position steals
	if (analytics.steal !== null && analytics.steal < 25) {
		add(
			'steal_too_low',
			'steal',
			'Passing up late-position steals',
			analytics.steal,
			32,
			55,
			32 - analytics.steal,
			10,
			`Your steal attempt rate from CO/BTN/SB is ${analytics.steal}% (baseline 32–55%). Opening wider in late position captures dead blinds and boosts your redline.`,
			['preflop_open']
		);
	}

	// 7. Flop C-bet too high or too low
	if (analytics.cbet !== null) {
		if (analytics.cbet > 80) {
			add(
				'cbet_too_high',
				'cbet',
				'C-betting too many flops automatically',
				analytics.cbet,
				45,
				70,
				analytics.cbet - 70,
				12,
				`You C-bet ${analytics.cbet}% of flops (baseline 45–70%). Betting weak hands on wet boards leaves your check-back range unprotected and burns chips vs callers.`,
				['cbet_ip', 'turn_barrel']
			);
		} else if (analytics.cbet < 35) {
			add(
				'cbet_too_low',
				'cbet',
				'Under-C-betting as the preflop aggressor',
				analytics.cbet,
				45,
				70,
				45 - analytics.cbet,
				12,
				`You C-bet only ${analytics.cbet}% of flops (baseline 45–70%). Checking back too many dry flops gives opponents free equity with overcards and draws.`,
				['cbet_ip']
			);
		}
	}

	// 8. Over-folding to flop C-bets
	if (analytics.fold_to_cbet !== null && analytics.fold_to_cbet > 58) {
		add(
			'fold_to_cbet_high',
			'fold_to_cbet',
			'Over-folding to flop C-bets',
			analytics.fold_to_cbet,
			35,
			50,
			analytics.fold_to_cbet - 50,
			10,
			`You fold to ${analytics.fold_to_cbet}% of flop C-bets (baseline 35–50%). Continuing with pairs, backdoor draws and check-raises keeps opponents from auto-profiting with any two cards.`,
			['facing_cbet']
		);
	}

	// 9. Low WWSF or low postflop aggression frequency (giving up too easily on flop/turn)
	if (analytics.wwsf !== null && analytics.wwsf < 38) {
		add(
			'wwsf_low',
			'wwsf',
			'Giving up too many pots postflop',
			analytics.wwsf,
			43,
			53,
			43 - analytics.wwsf,
			6,
			`You win ${analytics.wwsf}% of hands when seeing the flop (baseline 43–53%). Following through on good turn cards and fighting for checked pots improves non-showdown winnings.`,
			['turn_barrel', 'cbet_ip']
		);
	} else if (analytics.afq !== null && analytics.afq < 28) {
		add(
			'afq_low',
			'afq',
			'Low postflop aggression frequency',
			analytics.afq,
			34,
			52,
			34 - analytics.afq,
			8,
			`Your postflop aggression frequency is ${analytics.afq}% (baseline 34–52%). Betting and raising strong draws and value hands more often builds bigger pots and denies free cards.`,
			['turn_barrel', 'cbet_ip']
		);
	}

	// 10. Showdown calling leaks (WTSD / W$SD extremes)
	if (analytics.wtsd !== null && analytics.wtsd > 36 && (analytics.wsd ?? 100) < 46) {
		add(
			'river_overcalling',
			'wtsd',
			'Calling down too light to showdown',
			analytics.wtsd,
			24,
			33,
			analytics.wtsd - 33,
			5,
			`You go to showdown ${analytics.wtsd}% of the time (baseline 24–33%) while winning ${analytics.wsd ?? 0}% at showdown. Tighten up thin river bluff-catches when opponents show polarized strength.`,
			['river_bluff_catch']
		);
	} else if (analytics.wtsd !== null && analytics.wtsd < 18) {
		add(
			'river_overfolding',
			'wtsd',
			'Folding too many bluff-catchers before showdown',
			analytics.wtsd,
			24,
			33,
			24 - analytics.wtsd,
			6,
			`You reach showdown only ${analytics.wtsd}% of the time after seeing a flop (baseline 24–33%). Practice defending medium-strength hands against river bluffs.`,
			['river_bluff_catch', 'facing_cbet']
		);
	}

	candidates.sort((a, b) => b.score - a.score || (a.id < b.id ? -1 : 1));
	const leaks: DetectedLeak[] = candidates.slice(0, MAX_LEAKS).map((item) => ({
		id: item.id,
		metric: item.metric,
		title: item.title,
		severity: item.severity,
		observed: item.observed,
		baseline_min: item.baseline_min,
		baseline_max: item.baseline_max,
		unit: item.unit,
		explanation: item.explanation,
		recommended_drills: item.recommended_drills
	}));

	return {
		hands_analyzed: hands,
		min_sample_hands: MIN_LEAK_SAMPLE_HANDS,
		sufficient_sample: true,
		leaks
	};
}
