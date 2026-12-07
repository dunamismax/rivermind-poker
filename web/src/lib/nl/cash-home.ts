// Pure helpers for P13.1 (sit out next BB), P13.3 (cash auto-top-up, 200 BB deep
// stacks, cash antes, 30-min public rat-holing notice), and P14.1 (private home-game
// setup, live host controls, Run It Twice split readouts, Rabbit Hunting).
// Kept separate from `lobby.ts` and `table.ts` so `ios-display.spec.ts` stays in parity.

import type {
	AutoRebuyConfig,
	HandRunResult,
	Street,
	TableSummary,
	TableView
} from '../protocol-v2.ts';
import { potLines } from './bet.ts';

/** Buy-in depth tiers selectable on public cash tables (P13.3). */
export const PUBLIC_BUY_IN_DEPTHS = [100, 200] as const;

/** Quick depth presets selectable on private home-game tables (P14.1). */
export const PRIVATE_BUY_IN_DEPTHS = [40, 60, 100, 150, 200] as const;

/** Action clock options (seconds) for private home-game tables (P14.1). */
export const PRIVATE_ACTION_SECONDS = [15, 20, 30, 45, 60] as const;

/** Time bank options (seconds) for private home-game tables (P14.1). */
export const PRIVATE_TIME_BANK_SECONDS = [0, 30, 60] as const;

/** Maximum length for custom private table names (P14.1). */
export const MAX_TABLE_NAME_LENGTH = 48;

/** Buy-in choices (in big blinds) offered for a given `maxBuyInBb` depth tier. */
export function buyInOptionsForDepth(maxBuyInBb: number): number[] {
	const clamped = Math.max(40, Math.min(200, Math.floor(maxBuyInBb)));
	const base = [40, 70, 100, 150, 200].filter((bb) => bb <= clamped);
	if (!base.includes(clamped)) base.push(clamped);
	return base;
}

/** Affordable buy-in options (in big blinds) for `bigBlind`, `maxBuyInBb`, and wallet `balance`. */
export function affordableBuyInsForDepth(
	bigBlind: number,
	maxBuyInBb: number,
	balance: number | null
): number[] {
	if (!Number.isFinite(bigBlind) || bigBlind <= 0) return [];
	return buyInOptionsForDepth(maxBuyInBb).filter(
		(blinds) => balance === null || blinds * bigBlind <= balance
	);
}

/** Optional per-hand ante chip presets for a given `bigBlind` (always starts with 0 / None). */
export function anteChoicesFor(bigBlind: number): number[] {
	if (!Number.isFinite(bigBlind) || bigBlind < 2) return [0];
	const raw = [
		0,
		Math.max(1, Math.round(bigBlind * 0.1)),
		Math.max(1, Math.round(bigBlind * 0.2)),
		Math.max(1, Math.round(bigBlind * 0.25))
	].filter((value) => value <= bigBlind);
	return [...new Set(raw)].sort((a, b) => a - b);
}

/** Human-readable label for a cash-table ante option. */
export function anteOptionLabel(
	ante: number,
	bigBlind: number,
	format: (n: number) => string = (n) => n.toLocaleString('en-US')
): string {
	if (ante <= 0) return 'None';
	if (bigBlind > 0) {
		const pct = Math.round((ante / bigBlind) * 100);
		return `${format(ante)} (${pct}% BB)`;
	}
	return format(ante);
}

/** Whether a listed cash table uses 200 BB deep stacks (`max_buy_in >= 200 * big_blind`). */
export function isDeepStackTable(t: Pick<TableSummary, 'big_blind' | 'max_buy_in'>): boolean {
	return t.big_blind > 0 && t.max_buy_in >= t.big_blind * 200;
}

/** Compact label describing an active cash-table auto-top-up setting, or null when off. */
export function autoRebuyBadge(
	config: AutoRebuyConfig | null | undefined,
	format: (n: number) => string = (n) => n.toLocaleString('en-US')
): string | null {
	if (!config || config.mode === 'off') return null;
	if (config.mode === 'full_stack') {
		return config.target ? `Full (${format(config.target)})` : 'Full';
	}
	return config.threshold ? `Below ${format(config.threshold)}` : 'Below';
}

/** Effective minimum buy-in for this viewer, factoring in any 30-min public rat-holing floor. */
export function effectiveMinBuyIn(view: TableView): number {
	const base = view.settings.min_buy_in;
	const floor = view.you.min_buy_in_for_you ?? 0;
	return Math.max(base, floor);
}

/** Whether the 30-minute public cash-table rat-holing guard applies to this viewer right now. */
export function isRatHoled(view: TableView): boolean {
	return (
		!view.private &&
		!view.practice &&
		!view.tournament &&
		effectiveMinBuyIn(view) > view.settings.min_buy_in
	);
}

/** Concise, honest 30-minute public rat-holing notice for the buy-in dock, or null if not active. */
export function ratHoleNotice(
	view: TableView,
	format: (n: number) => string = (n) => n.toLocaleString('en-US')
): string | null {
	if (!isRatHoled(view)) return null;
	const floor = effectiveMinBuyIn(view);
	return `30-minute public table rule: returning here requires buying in for at least ${format(floor)}.`;
}

/** Per-run winner summary lines for a Run It Twice showdown (`runs.length === 2`, P14.1). */
export function runItTwiceLines(
	runs: readonly HandRunResult[],
	nameOf: (seat: number) => string,
	format: (n: number) => string = (n) => n.toLocaleString('en-US')
): { run: number; text: string }[] {
	return runs.map((run, idx) => {
		const lines = potLines(
			{
				pots: run.pots,
				uncalled: null,
				showdown: true,
				shown: [],
				mucked: [],
				winnings: run.winnings,
				net: []
			},
			nameOf,
			format
		);
		return {
			run: idx + 1,
			text: `Run ${idx + 1}: ${lines.join(' · ')}`
		};
	});
}

/** Capitalized street name for a Rabbit Hunt reveal. */
export function rabbitStreetLabel(street: Street): string {
	switch (street) {
		case 'flop':
			return 'Flop';
		case 'turn':
			return 'Turn';
		case 'river':
			return 'River';
		default:
			return 'Pre-flop';
	}
}
