// An all-in runout, street by street (P6A.16). When everyone left in a hand is all
// in, the engine deals the rest of the board in one step, so the hand ends with the
// board complete. A page and the app show those streets one at a time, a beat
// apart, before the result; the server waits the beats out before the next deal.
// Browser-safe and free of `$lib` imports, so the server, the page and Node's
// scripts load it as it is. Ported to the app as `Runout.swift`.

/** Seconds between the streets of an all-in runout. */
export const RUNOUT_BEAT = 1.2;

/** Board cards on the table once each street is dealt: pre-flop, flop, turn, river. */
const BOARD_AT = [0, 3, 4, 5] as const;

/** The protocol's street labels, in order. */
const STREETS = ['pre-flop', 'flop', 'turn', 'river'] as const;

/**
 * The board's length after each street a runout dealt, in the order they are shown:
 * `[3, 4, 5]` for a hand whose last action was pre-flop and whose board is complete,
 * `[5]` for one that went all in on the turn, and none when the betting reached the
 * river or the hand ended without a full board. `lastStreet` is the street of the
 * hand's last action, as a number (0 to 3) or the protocol's label; null when nobody
 * acted, as when the blinds put everyone all in.
 */
export function runoutSteps(lastStreet: number | string | null, board: number): number[] {
	const street =
		lastStreet === null
			? 0
			: typeof lastStreet === 'number'
				? lastStreet
				: STREETS.indexOf(lastStreet as (typeof STREETS)[number]);
	if (street < 0 || street > 3) return [];
	const steps: number[] = [];
	for (let next = street + 1; next <= 3; next++) {
		if (BOARD_AT[next] <= board) steps.push(BOARD_AT[next]);
	}
	return steps;
}

/** The board's length when the hand's last action was taken. */
export function boardBeforeRunout(lastStreet: number | string | null, board: number): number {
	const steps = runoutSteps(lastStreet, board);
	return steps.length === 0 ? board : steps[0] === 3 ? 0 : steps[0] - 1;
}
