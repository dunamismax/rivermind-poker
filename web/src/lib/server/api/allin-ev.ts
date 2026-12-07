/**
 * Exact all-in showdown equity and EV calculation (P15.2).
 *
 * When a hand reaches an all-in runout before the river (`state.result.tabled === true`
 * and the last betting action occurred before the river), every remaining live player is
 * locked into the main and side pots with zero further decisions. This module computes each
 * seat's exact expected winnings across every possible completion of the remaining unseen
 * board cards (excluding only the known board prefix and live players' hole cards — never
 * folded hole cards, preserving D-2).
 *
 * - River all-ins (5 board cards already known): deterministic, EV equals actual net.
 * - Turn all-ins (4 board cards known, 1 card to come): exact enumeration (<= 44 rivers).
 * - Flop all-ins (3 board cards known, 2 cards to come): exact enumeration (<= 990 pairs).
 * - Preflop all-ins (0 board cards known, 5 cards to come): exact combinatorial evaluation
 *   over the 6,162 five-card rank multisets plus mutually exclusive per-suit flush
 *   adjustments (since at most one suit can appear >= 3 times on a 5-card board). This is
 *   mathematically identical to enumerating all C(52 - 2k, 5) boards individually, in a
 *   few milliseconds for 2 to 9 live players.
 */
import { DECK_SIZE } from '../../engine/cards.ts';
import { PREFLOP, FLOP, TURN, RIVER, type HandState, type HoleCards } from '../engine/state.ts';
import type { Pot } from '../engine/pots.ts';

// 13-bit rank-mask lookup tables, built once on module load.
// Rank bits: 0 = Two .. 12 = Ace. Higher score means a stronger hand.
const MASK_SIZE = 1 << 13;
const STRAIGHT_TOP = new Int8Array(MASK_SIZE).fill(-1);
const HIGH_BIT = new Int8Array(MASK_SIZE).fill(-1);
const TOP2_MASK = new Uint16Array(MASK_SIZE);
const TOP3_MASK = new Uint16Array(MASK_SIZE);
const TOP5_MASK = new Uint16Array(MASK_SIZE);
const FLUSH_SCORE = new Int32Array(MASK_SIZE);

const WHEEL_MASK = (1 << 12) | 0b1111; // A-5-4-3-2

function initTables(): void {
	for (let m = 0; m < MASK_SIZE; m++) {
		// Highest straight present in mask m (12 = A-high down to 3 = 5-high wheel).
		let top = -1;
		for (let hi = 12; hi >= 4; hi--) {
			const need = 0b11111 << (hi - 4);
			if ((m & need) === need) {
				top = hi;
				break;
			}
		}
		if (top === -1 && (m & WHEEL_MASK) === WHEEL_MASK) top = 3;
		STRAIGHT_TOP[m] = top;

		// Top 1, 2, 3, 5 bits set in mask m.
		let count = 0;
		let t2 = 0;
		let t3 = 0;
		let t5 = 0;
		for (let r = 12; r >= 0; r--) {
			const bit = 1 << r;
			if ((m & bit) !== 0) {
				if (count === 0) HIGH_BIT[m] = r;
				if (count < 2) t2 |= bit;
				if (count < 3) t3 |= bit;
				if (count < 5) t5 |= bit;
				count++;
			}
		}
		TOP2_MASK[m] = t2;
		TOP3_MASK[m] = t3;
		TOP5_MASK[m] = t5;

		if (count >= 5) {
			FLUSH_SCORE[m] = top >= 0 ? (8 << 20) | top : (5 << 20) | t5;
		}
	}
}
initTables();

/**
 * Exact non-flush 7-card hand score from a 13-element rank-count array and its 13-bit mask.
 * Higher score is strictly better, order-isomorphic to `evaluator.evaluate` (inverted).
 */
export function scoreNonFlush(counts: Int8Array, mask: number): number {
	let quad = -1;
	let trips1 = -1;
	let trips2 = -1;
	let pair1 = -1;
	let pair2 = -1;
	for (let r = 12; r >= 0; r--) {
		const c = counts[r];
		if (c === 4) {
			quad = r;
		} else if (c === 3) {
			if (trips1 === -1) trips1 = r;
			else trips2 = r;
		} else if (c === 2) {
			if (pair1 === -1) pair1 = r;
			else if (pair2 === -1) pair2 = r;
		}
	}
	if (quad !== -1) {
		return (7 << 20) | (quad << 4) | HIGH_BIT[mask ^ (1 << quad)];
	}
	if (trips1 !== -1 && (trips2 !== -1 || pair1 !== -1)) {
		const pair = Math.max(trips2, pair1);
		return (6 << 20) | (trips1 << 4) | pair;
	}
	const straight = STRAIGHT_TOP[mask];
	if (straight !== -1) {
		return (4 << 20) | straight;
	}
	if (trips1 !== -1) {
		return (3 << 20) | (trips1 << 13) | TOP2_MASK[mask ^ (1 << trips1)];
	}
	if (pair1 !== -1 && pair2 !== -1) {
		return (2 << 20) | (pair1 << 8) | (pair2 << 4) | HIGH_BIT[mask ^ (1 << pair1) ^ (1 << pair2)];
	}
	if (pair1 !== -1) {
		return (1 << 20) | (pair1 << 13) | TOP3_MASK[mask ^ (1 << pair1)];
	}
	return TOP5_MASK[mask];
}

const EVAL_COUNTS = new Int8Array(13);

/** Fast exact 7-card hand score for 7 card indices `0..51`. Higher is strictly better. */
export function scoreSeven(
	c0: number,
	c1: number,
	c2: number,
	c3: number,
	c4: number,
	c5: number,
	c6: number
): number {
	let m0 = 0;
	let m1 = 0;
	let m2 = 0;
	let m3 = 0;
	let n0 = 0;
	let n1 = 0;
	let n2 = 0;
	let n3 = 0;

	const r0 = c0 >> 2;
	const r1 = c1 >> 2;
	const r2 = c2 >> 2;
	const r3 = c3 >> 2;
	const r4 = c4 >> 2;
	const r5 = c5 >> 2;
	const r6 = c6 >> 2;

	let s = c0 & 3;
	if (s === 0) {
		m0 |= 1 << r0;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r0;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r0;
		n2++;
	} else {
		m3 |= 1 << r0;
		n3++;
	}

	s = c1 & 3;
	if (s === 0) {
		m0 |= 1 << r1;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r1;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r1;
		n2++;
	} else {
		m3 |= 1 << r1;
		n3++;
	}

	s = c2 & 3;
	if (s === 0) {
		m0 |= 1 << r2;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r2;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r2;
		n2++;
	} else {
		m3 |= 1 << r2;
		n3++;
	}

	s = c3 & 3;
	if (s === 0) {
		m0 |= 1 << r3;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r3;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r3;
		n2++;
	} else {
		m3 |= 1 << r3;
		n3++;
	}

	s = c4 & 3;
	if (s === 0) {
		m0 |= 1 << r4;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r4;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r4;
		n2++;
	} else {
		m3 |= 1 << r4;
		n3++;
	}

	s = c5 & 3;
	if (s === 0) {
		m0 |= 1 << r5;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r5;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r5;
		n2++;
	} else {
		m3 |= 1 << r5;
		n3++;
	}

	s = c6 & 3;
	if (s === 0) {
		m0 |= 1 << r6;
		n0++;
	} else if (s === 1) {
		m1 |= 1 << r6;
		n1++;
	} else if (s === 2) {
		m2 |= 1 << r6;
		n2++;
	} else {
		m3 |= 1 << r6;
		n3++;
	}

	const flushMask = n0 >= 5 ? m0 : n1 >= 5 ? m1 : n2 >= 5 ? m2 : n3 >= 5 ? m3 : 0;
	if (flushMask !== 0) {
		// A 7-card hand with a flush cannot hold quads or a full house; straight flush beats all.
		return FLUSH_SCORE[flushMask];
	}

	const mask = m0 | m1 | m2 | m3;
	EVAL_COUNTS.fill(0);
	EVAL_COUNTS[r0]++;
	EVAL_COUNTS[r1]++;
	EVAL_COUNTS[r2]++;
	EVAL_COUNTS[r3]++;
	EVAL_COUNTS[r4]++;
	EVAL_COUNTS[r5]++;
	EVAL_COUNTS[r6]++;
	return scoreNonFlush(EVAL_COUNTS, mask);
}

/** Binomial coefficient C(n, k) for 0 <= k <= 5 and 0 <= n <= 4. */
function chooseSmall(n: number, k: number): number {
	if (k < 0 || k > n) return 0;
	if (k === 0 || k === n) return 1;
	if (k === 1 || k === n - 1) return n;
	// Only remaining case with n <= 4 is C(4, 2) = 6.
	return 6;
}

interface CompactPot {
	amount: number;
	/** Indices into `live` array (`0 .. live.length - 1`). */
	eligible: number[];
}

/** Award every pot's weighted shares into `evSum` (indexed by `live` index) given `scores`. */
function awardPots(
	pots: readonly CompactPot[],
	scores: Int32Array,
	weight: number,
	evSum: Float64Array
): void {
	for (let p = 0; p < pots.length; p++) {
		const pot = pots[p];
		const elig = pot.eligible;
		let best = -1;
		let ties = 0;
		for (let i = 0; i < elig.length; i++) {
			const sc = scores[elig[i]];
			if (sc > best) {
				best = sc;
				ties = 1;
			} else if (sc === best) {
				ties++;
			}
		}
		const share = (pot.amount * weight) / ties;
		for (let i = 0; i < elig.length; i++) {
			const idx = elig[i];
			if (scores[idx] === best) evSum[idx] += share;
		}
	}
}

/**
 * Exact preflop 5-card runout EV using rank multisets + mutually exclusive per-suit flush
 * adjustments. Returns exact expected winnings per `live` index.
 */
function exactPreflopEv(
	holes: readonly HoleCards[],
	pots: readonly CompactPot[],
	dead: Uint8Array
): Float64Array {
	const k = holes.length;
	const evSum = new Float64Array(k);

	// Remaining card counts per rank (0..12) across all suits, and per suit (0..3).
	const availRank = new Int8Array(13);
	const availSuitCards: number[][] = [[], [], [], []];
	const availNonSuitRank: Int8Array[] = [
		new Int8Array(13),
		new Int8Array(13),
		new Int8Array(13),
		new Int8Array(13)
	];
	for (let c = 0; c < DECK_SIZE; c++) {
		if (dead[c]) continue;
		const r = c >> 2;
		const s = c & 3;
		availRank[r]++;
		availSuitCards[s].push(r);
		for (let other = 0; other < 4; other++) {
			if (other !== s) availNonSuitRank[other][r]++;
		}
	}

	// Precompute each live player's hole ranks and per-suit hole bitmasks & counts.
	const hRank0 = new Int8Array(k);
	const hRank1 = new Int8Array(k);
	const hMask = new Int32Array(k);
	const hSuitMask = [new Int32Array(k), new Int32Array(k), new Int32Array(k), new Int32Array(k)];
	const hSuitCount = [new Int8Array(k), new Int8Array(k), new Int8Array(k), new Int8Array(k)];
	const maxSuitCount = new Int8Array(4);
	for (let p = 0; p < k; p++) {
		const [c0, c1] = holes[p];
		const r0 = c0 >> 2;
		const r1 = c1 >> 2;
		const s0 = c0 & 3;
		const s1 = c1 & 3;
		hRank0[p] = r0;
		hRank1[p] = r1;
		hMask[p] = (1 << r0) | (1 << r1);
		hSuitMask[s0][p] |= 1 << r0;
		hSuitCount[s0][p]++;
		hSuitMask[s1][p] |= 1 << r1;
		hSuitCount[s1][p]++;
	}
	for (let s = 0; s < 4; s++) {
		let mx = 0;
		for (let p = 0; p < k; p++) if (hSuitCount[s][p] > mx) mx = hSuitCount[s][p];
		maxSuitCount[s] = mx;
	}

	const boardCounts = new Int8Array(13);
	const pCounts = new Int8Array(13);
	const nfScores = new Int32Array(k);
	const actualScores = new Int32Array(k);

	const scoreAllNonFlush = (boardMask: number): void => {
		for (let p = 0; p < k; p++) {
			for (let r = 0; r < 13; r++) pCounts[r] = boardCounts[r];
			pCounts[hRank0[p]]++;
			pCounts[hRank1[p]]++;
			nfScores[p] = scoreNonFlush(pCounts, boardMask | hMask[p]);
		}
	};

	// Pass 1: All 5-card rank multisets r0 <= r1 <= r2 <= r3 <= r4 (at most 6,162 iterations).
	let totalBoards = 0;
	for (let r0 = 0; r0 < 13; r0++) {
		if (availRank[r0] === 0) continue;
		boardCounts[r0]++;
		for (let r1 = r0; r1 < 13; r1++) {
			if (boardCounts[r1] >= availRank[r1]) continue;
			boardCounts[r1]++;
			for (let r2 = r1; r2 < 13; r2++) {
				if (boardCounts[r2] >= availRank[r2]) continue;
				boardCounts[r2]++;
				for (let r3 = r2; r3 < 13; r3++) {
					if (boardCounts[r3] >= availRank[r3]) continue;
					boardCounts[r3]++;
					for (let r4 = r3; r4 < 13; r4++) {
						if (boardCounts[r4] >= availRank[r4]) continue;
						boardCounts[r4]++;
						let ways = 1;
						// Multiply C(availRank[r], boardCounts[r]) over the distinct ranks present.
						ways *= chooseSmall(availRank[r0], boardCounts[r0]);
						if (r1 !== r0) ways *= chooseSmall(availRank[r1], boardCounts[r1]);
						if (r2 !== r1) ways *= chooseSmall(availRank[r2], boardCounts[r2]);
						if (r3 !== r2) ways *= chooseSmall(availRank[r3], boardCounts[r3]);
						if (r4 !== r3) ways *= chooseSmall(availRank[r4], boardCounts[r4]);
						if (ways > 0) {
							totalBoards += ways;
							const bMask = (1 << r0) | (1 << r1) | (1 << r2) | (1 << r3) | (1 << r4);
							scoreAllNonFlush(bMask);
							awardPots(pots, nfScores, ways, evSum);
						}
						boardCounts[r4]--;
					}
					boardCounts[r3]--;
				}
				boardCounts[r2]--;
			}
			boardCounts[r1]--;
		}
		boardCounts[r0]--;
	}

	// Pass 2: Mutually exclusive flush adjustments per suit s (for m = 5 - maxSuitCount[s] .. 5).
	const applyFlushDelta = (
		s: number,
		m: number,
		suitBoardMask: number,
		boardMask: number,
		ways: number
	) => {
		scoreAllNonFlush(boardMask);
		let anyFlush = false;
		for (let p = 0; p < k; p++) {
			let sc = nfScores[p];
			if (hSuitCount[s][p] + m >= 5) {
				const fs = FLUSH_SCORE[suitBoardMask | hSuitMask[s][p]];
				if (fs > sc) {
					sc = fs;
					anyFlush = true;
				}
			}
			actualScores[p] = sc;
		}
		if (!anyFlush) return;
		awardPots(pots, actualScores, ways, evSum);
		awardPots(pots, nfScores, -ways, evSum);
	};

	for (let s = 0; s < 4; s++) {
		const suitRanks = availSuitCards[s];
		const sn = suitRanks.length;
		const otherAvail = availNonSuitRank[s];
		const minM = 5 - maxSuitCount[s];

		// m = 5: all 5 board cards are suit s (always possible when sn >= 5).
		if (minM <= 5 && sn >= 5) {
			for (let a = 0; a < sn - 4; a++) {
				const ra = suitRanks[a];
				boardCounts[ra]++;
				for (let b = a + 1; b < sn - 3; b++) {
					const rb = suitRanks[b];
					boardCounts[rb]++;
					for (let c = b + 1; c < sn - 2; c++) {
						const rc = suitRanks[c];
						boardCounts[rc]++;
						for (let d = c + 1; d < sn - 1; d++) {
							const rd = suitRanks[d];
							boardCounts[rd]++;
							for (let e = d + 1; e < sn; e++) {
								const re = suitRanks[e];
								boardCounts[re]++;
								const sm = (1 << ra) | (1 << rb) | (1 << rc) | (1 << rd) | (1 << re);
								applyFlushDelta(s, 5, sm, sm, 1);
								boardCounts[re]--;
							}
							boardCounts[rd]--;
						}
						boardCounts[rc]--;
					}
					boardCounts[rb]--;
				}
				boardCounts[ra]--;
			}
		}

		// m = 4: 4 board cards of suit s, 1 card of another suit.
		if (minM <= 4 && sn >= 4) {
			for (let a = 0; a < sn - 3; a++) {
				const ra = suitRanks[a];
				boardCounts[ra]++;
				for (let b = a + 1; b < sn - 2; b++) {
					const rb = suitRanks[b];
					boardCounts[rb]++;
					for (let c = b + 1; c < sn - 1; c++) {
						const rc = suitRanks[c];
						boardCounts[rc]++;
						for (let d = c + 1; d < sn; d++) {
							const rd = suitRanks[d];
							boardCounts[rd]++;
							const sm = (1 << ra) | (1 << rb) | (1 << rc) | (1 << rd);
							for (let o0 = 0; o0 < 13; o0++) {
								const ways = otherAvail[o0];
								if (ways === 0) continue;
								boardCounts[o0]++;
								applyFlushDelta(s, 4, sm, sm | (1 << o0), ways);
								boardCounts[o0]--;
							}
							boardCounts[rd]--;
						}
						boardCounts[rc]--;
					}
					boardCounts[rb]--;
				}
				boardCounts[ra]--;
			}
		}

		// m = 3: 3 board cards of suit s, 2 cards of other suits (only when some player has 2 cards of suit s).
		if (minM <= 3 && sn >= 3) {
			for (let a = 0; a < sn - 2; a++) {
				const ra = suitRanks[a];
				boardCounts[ra]++;
				for (let b = a + 1; b < sn - 1; b++) {
					const rb = suitRanks[b];
					boardCounts[rb]++;
					for (let c = b + 1; c < sn; c++) {
						const rc = suitRanks[c];
						boardCounts[rc]++;
						const sm = (1 << ra) | (1 << rb) | (1 << rc);
						for (let o0 = 0; o0 < 13; o0++) {
							const av0 = otherAvail[o0];
							if (av0 === 0) continue;
							boardCounts[o0]++;
							// o1 === o0
							if (av0 >= 2) {
								const ways = (av0 * (av0 - 1)) >> 1;
								boardCounts[o0]++;
								applyFlushDelta(s, 3, sm, sm | (1 << o0), ways);
								boardCounts[o0]--;
							}
							// o1 > o0
							for (let o1 = o0 + 1; o1 < 13; o1++) {
								const av1 = otherAvail[o1];
								if (av1 === 0) continue;
								boardCounts[o1]++;
								applyFlushDelta(s, 3, sm, sm | (1 << o0) | (1 << o1), av0 * av1);
								boardCounts[o1]--;
							}
							boardCounts[o0]--;
						}
						boardCounts[rc]--;
					}
					boardCounts[rb]--;
				}
				boardCounts[ra]--;
			}
		}
	}

	if (totalBoards > 0) {
		for (let p = 0; p < k; p++) evSum[p] /= totalBoards;
	}
	return evSum;
}

/**
 * Exact expected winnings from pots for every seat of a finished hand, at the moment
 * all-in occurred (when `state.result.tabled` and the last betting action occurred before
 * the river). For non-all-in hands or river all-ins, returns `state.result.winnings`.
 */
export function allInEvWinnings(state: HandState): number[] {
	const seats = state.startingStacks.length;
	const result = state.result;
	if (!result) return new Array<number>(seats).fill(0);
	if (!result.tabled || !result.showdown || result.pots.length === 0) {
		return [...result.winnings];
	}

	const lastStreet =
		state.actions.length > 0 ? state.actions[state.actions.length - 1].street : PREFLOP;
	if (lastStreet >= RIVER) return [...result.winnings];

	const boardCount =
		lastStreet === PREFLOP ? 0 : lastStreet === FLOP ? 3 : lastStreet === TURN ? 4 : 5;
	if (boardCount >= 5 || state.board.length < boardCount) return [...result.winnings];

	const live: number[] = [];
	for (let s = 0; s < seats; s++) {
		if (state.dealtIn[s] && !state.folded[s]) live.push(s);
	}
	if (live.length < 2) return [...result.winnings];

	const seatToLive = new Map<number, number>();
	const holes: HoleCards[] = [];
	const dead = new Uint8Array(DECK_SIZE);
	for (let i = 0; i < live.length; i++) {
		const s = live[i];
		const hole = state.holeCards[s];
		if (!hole) return [...result.winnings];
		seatToLive.set(s, i);
		holes.push(hole);
		dead[hole[0]] = 1;
		dead[hole[1]] = 1;
	}
	const boardPrefix = state.board.slice(0, boardCount);
	for (const c of boardPrefix) dead[c] = 1;

	const compactPots: CompactPot[] = [];
	const fixedWinnings = new Float64Array(seats);
	for (const pot of result.pots as readonly Pot[]) {
		const elig = pot.eligible
			.map((s) => seatToLive.get(s))
			.filter((idx): idx is number => idx !== undefined);
		if (elig.length === 0) continue;
		if (elig.length === 1) {
			fixedWinnings[live[elig[0]]] += pot.amount;
			continue;
		}
		compactPots.push({ amount: pot.amount, eligible: elig });
	}
	if (compactPots.length === 0) return Array.from(fixedWinnings);

	let evLive: Float64Array;
	if (boardCount === 0) {
		evLive = exactPreflopEv(holes, compactPots, dead);
	} else {
		const rem: number[] = [];
		for (let c = 0; c < DECK_SIZE; c++) if (!dead[c]) rem.push(c);
		const k = holes.length;
		const scores = new Int32Array(k);
		const evSum = new Float64Array(k);
		let boards = 0;
		if (boardCount === 4) {
			const [b0, b1, b2, b3] = boardPrefix;
			for (let i = 0; i < rem.length; i++) {
				const b4 = rem[i];
				for (let p = 0; p < k; p++) {
					const [h0, h1] = holes[p];
					scores[p] = scoreSeven(h0, h1, b0, b1, b2, b3, b4);
				}
				awardPots(compactPots, scores, 1, evSum);
				boards++;
			}
		} else {
			// boardCount === 3 (flop all-in: enumerate all turn+river pairs)
			const [b0, b1, b2] = boardPrefix;
			for (let i = 0; i < rem.length - 1; i++) {
				const b3 = rem[i];
				for (let j = i + 1; j < rem.length; j++) {
					const b4 = rem[j];
					for (let p = 0; p < k; p++) {
						const [h0, h1] = holes[p];
						scores[p] = scoreSeven(h0, h1, b0, b1, b2, b3, b4);
					}
					awardPots(compactPots, scores, 1, evSum);
					boards++;
				}
			}
		}
		if (boards > 0) for (let p = 0; p < k; p++) evSum[p] /= boards;
		evLive = evSum;
	}

	const winnings = Array.from(fixedWinnings);
	for (let i = 0; i < live.length; i++) {
		winnings[live[i]] += evLive[i];
	}
	return winnings;
}
