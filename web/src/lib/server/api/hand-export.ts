/**
 * Personal hand-history exports (P15.1): PokerStars text, Poker Hand History (PHH /
 * TOML), and structured JSON. Strictly personal downloads for the authenticated player
 * who was dealt into the hand — never public shared links (D-37) — and strictly bound
 * by D-2: unseen or mucked opponent hole cards never appear in any output format.
 */
import { cardStr } from '../../engine/cards.ts';
import { describe, evaluate } from '../../engine/evaluator.ts';
import { replayRecord } from '../engine/history.ts';
import { FLOP, PREFLOP, RIVER, TURN, seatOrder, type HandState } from '../engine/state.ts';
import type { HandBookmark, PlayedHand } from './hands.ts';
import { handDetail } from './views.ts';

export const EXPORT_FORMATS = ['pokerstars', 'phh', 'json'] as const;
export type ExportFormat = (typeof EXPORT_FORMATS)[number];

export interface ExportFile {
	contentType: string;
	extension: string;
	body: string;
}

/** Voluntary post-hand shown seats recorded on a hand history document (P8.1). */
function voluntaryShownOf(record: Record<string, unknown>, seatCount: number): number[] {
	const raw = record.voluntary_shown;
	if (!Array.isArray(raw)) return [];
	const out: number[] = [];
	for (const value of raw) {
		if (Number.isInteger(value) && value >= 0 && value < seatCount && !out.includes(value)) {
			out.push(value);
		}
	}
	return out;
}

/** All seats whose hole cards `viewerSeat` is permitted to see (D-2). */
function visibleSeatsOf(played: PlayedHand, state: HandState): Set<number> {
	const result = state.result;
	if (result === null) throw new Error(`hand ${played.handId} is not over`);
	const extra = voluntaryShownOf(played.record, state.startingStacks.length).filter(
		(s) => state.dealtIn[s] && !state.folded[s] && !result.shown.includes(s)
	);
	return new Set([...result.shown, ...extra]);
}

function utcStamp(at: number): {
	date: string;
	time: string;
	year: number;
	month: number;
	day: number;
} {
	const d = new Date(Math.max(0, at) * 1000);
	const pad = (n: number) => String(n).padStart(2, '0');
	const year = d.getUTCFullYear();
	const month = d.getUTCMonth() + 1;
	const day = d.getUTCDate();
	return {
		year,
		month,
		day,
		date: `${year}/${pad(month)}/${pad(day)}`,
		time: `${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}:${pad(d.getUTCSeconds())}`
	};
}

function seatNames(played: PlayedHand): Map<number, string> {
	return new Map(played.seats.map((s) => [s.seat, s.name]));
}

function seatName(names: Map<number, string>, seat: number): string {
	return names.get(seat) ?? `Seat ${seat + 1}`;
}

function potLabel(index: number, totalPots: number): string {
	if (totalPots <= 1) return 'pot';
	if (index === 0) return 'main pot';
	return totalPots === 2 ? 'side pot' : `side pot-${index}`;
}

/** Format one played hand in standard PokerStars No-Limit Hold'em text format (D-2 safe). */
export function formatPokerStars(played: PlayedHand, viewerSeat: number): string {
	const state = replayRecord(played.record);
	const result = state.result;
	if (result === null) throw new Error(`hand ${played.handId} is not over`);
	const shown = visibleSeatsOf(played, state);
	const names = seatNames(played);
	const seatCount = state.startingStacks.length;
	const stamp = utcStamp(played.at);
	const { smallBlind, bigBlind } = state.config;
	const lines: string[] = [];

	if (played.tournament) {
		lines.push(
			`PokerStars Hand #${played.handId}: Tournament #${played.tableId}, Play Money Hold'em No Limit - Level I (${smallBlind}/${bigBlind}) - ${stamp.date} ${stamp.time} UTC`
		);
	} else {
		lines.push(
			`PokerStars Hand #${played.handId}:  Hold'em No Limit (${smallBlind}/${bigBlind}) - ${stamp.date} ${stamp.time} UTC`
		);
	}
	const safeTable = played.tableName.replaceAll("'", '');
	lines.push(`Table '${safeTable}' ${seatCount}-max Seat #${state.button + 1} is the button`);

	for (let seat = 0; seat < seatCount; seat++) {
		if (!state.dealtIn[seat]) continue;
		const stack = state.startingStacks[seat] ?? 0;
		lines.push(`Seat ${seat + 1}: ${seatName(names, seat)} (${stack} in chips)`);
	}

	// Track each seat's current street bet so raises can report "raises X to Y".
	const streetBets = new Array<number>(seatCount).fill(0);
	let currentBet = 0;
	for (const post of state.posts) {
		const who = seatName(names, post.seat);
		const suffix = post.allIn ? ' and is all-in' : '';
		if (post.kind === 'ante') {
			lines.push(`${who}: posts the ante ${post.amount}${suffix}`);
		} else if (post.kind === 'small_blind') {
			streetBets[post.seat] += post.amount;
			currentBet = Math.max(currentBet, streetBets[post.seat]);
			lines.push(`${who}: posts small blind ${post.amount}${suffix}`);
		} else {
			streetBets[post.seat] += post.amount;
			currentBet = Math.max(currentBet, streetBets[post.seat]);
			lines.push(`${who}: posts big blind ${post.amount}${suffix}`);
		}
	}

	lines.push('*** HOLE CARDS ***');
	const viewerHole = state.holeCards[viewerSeat];
	if (viewerHole) {
		lines.push(`Dealt to ${seatName(names, viewerSeat)} [${viewerHole.map(cardStr).join(' ')}]`);
	}

	const board = state.board.map(cardStr);
	const actionsByStreet = (street: number) => state.actions.filter((a) => a.street === street);

	const writeActions = (street: number) => {
		if (street !== PREFLOP) {
			streetBets.fill(0);
			currentBet = 0;
		}
		for (const action of actionsByStreet(street)) {
			const who = seatName(names, action.seat);
			const suffix = action.allIn ? ' and is all-in' : '';
			switch (action.kind) {
				case 'fold':
					lines.push(`${who}: folds`);
					break;
				case 'check':
					lines.push(`${who}: checks`);
					break;
				case 'call':
					streetBets[action.seat] += action.added;
					lines.push(`${who}: calls ${action.added}${suffix}`);
					break;
				case 'bet':
					streetBets[action.seat] = action.to;
					currentBet = action.to;
					lines.push(`${who}: bets ${action.to}${suffix}`);
					break;
				case 'raise': {
					const raiseBy = Math.max(0, action.to - currentBet);
					streetBets[action.seat] = action.to;
					currentBet = Math.max(currentBet, action.to);
					lines.push(`${who}: raises ${raiseBy} to ${action.to}${suffix}`);
					break;
				}
			}
		}
	};

	writeActions(PREFLOP);
	if (board.length >= 3) {
		lines.push(`*** FLOP *** [${board.slice(0, 3).join(' ')}]`);
		writeActions(FLOP);
	}
	if (board.length >= 4) {
		lines.push(`*** TURN *** [${board.slice(0, 3).join(' ')}] [${board[3]}]`);
		writeActions(TURN);
	}
	if (board.length >= 5) {
		lines.push(`*** RIVER *** [${board.slice(0, 4).join(' ')}] [${board[4]}]`);
		writeActions(RIVER);
	}

	if (result.uncalled !== null) {
		const [seat, amount] = result.uncalled;
		lines.push(`Uncalled bet (${amount}) returned to ${seatName(names, seat)}`);
	}

	if (result.showdown) {
		lines.push('*** SHOW DOWN ***');
		for (let seat = 0; seat < seatCount; seat++) {
			if (!state.dealtIn[seat] || state.folded[seat]) continue;
			const who = seatName(names, seat);
			const hole = state.holeCards[seat];
			if (shown.has(seat) && hole) {
				const handDesc =
					state.board.length >= 3 ? ` (${describe(evaluate([...hole, ...state.board]))})` : '';
				lines.push(`${who}: shows [${hole.map(cardStr).join(' ')}]${handDesc}`);
			} else if (result.mucked.includes(seat)) {
				lines.push(`${who}: mucks hand`);
			}
		}
	} else {
		for (const seat of [...shown].sort((a, b) => a - b)) {
			const hole = state.holeCards[seat];
			if (hole) lines.push(`${seatName(names, seat)}: shows [${hole.map(cardStr).join(' ')}]`);
		}
	}

	result.pots.forEach((pot, index) => {
		const label = potLabel(index, result.pots.length);
		pot.winners.forEach((seat, i) => {
			const share = pot.shares[i] ?? 0;
			if (share > 0) lines.push(`${seatName(names, seat)} collected ${share} from ${label}`);
		});
	});

	lines.push('*** SUMMARY ***');
	const totalPot = result.pots.reduce((sum, pot) => sum + pot.amount, 0);
	if (result.pots.length > 1) {
		const breakdown = result.pots
			.map((pot, i) =>
				i === 0
					? `Main pot ${pot.amount}`
					: `Side pot${result.pots.length > 2 ? `-${i}` : ''} ${pot.amount}`
			)
			.join('. ');
		lines.push(`Total pot ${totalPot} ${breakdown}. | Rake 0`);
	} else {
		lines.push(`Total pot ${totalPot} | Rake 0`);
	}
	if (board.length > 0) {
		lines.push(`Board [${board.join(' ')}]`);
	}

	const foldStreet = new Map<number, number>();
	for (const action of state.actions) {
		if (action.kind === 'fold') foldStreet.set(action.seat, action.street);
	}
	const streetWord = (s: number | undefined) =>
		s === PREFLOP
			? 'before Flop'
			: s === FLOP
				? 'on the Flop'
				: s === TURN
					? 'on the Turn'
					: 'on the River';

	for (let seat = 0; seat < seatCount; seat++) {
		if (!state.dealtIn[seat]) continue;
		const who = seatName(names, seat);
		const tags: string[] = [];
		if (seat === state.button) tags.push('button');
		if (seat === state.smallBlindSeat) tags.push('small blind');
		if (seat === state.bigBlindSeat) tags.push('big blind');
		const role = tags.length ? ` (${tags.join(') (')})` : '';
		const won = result.winnings[seat] ?? 0;
		const hole = state.holeCards[seat];
		let outcome: string;
		if (state.folded[seat]) {
			outcome = `folded ${streetWord(foldStreet.get(seat))}`;
		} else if (result.showdown && shown.has(seat) && hole) {
			const handDesc =
				state.board.length >= 3 ? ` with ${describe(evaluate([...hole, ...state.board]))}` : '';
			outcome =
				won > 0
					? `showed [${hole.map(cardStr).join(' ')}] and won (${won})${handDesc}`
					: `showed [${hole.map(cardStr).join(' ')}] and lost${handDesc}`;
		} else if (won > 0) {
			outcome = `collected (${won})`;
		} else {
			outcome = 'mucked';
		}
		lines.push(`Seat ${seat + 1}: ${who}${role} ${outcome}`);
	}

	return lines.join('\n') + '\n';
}

function tomlString(value: string): string {
	return JSON.stringify(value);
}

/**
 * Format one played hand in Poker Hand History (PHH, TOML) format (D-2 safe: unseen
 * opponent hole cards are written as `'????'`).
 */
export function formatPhh(played: PlayedHand, viewerSeat: number): string {
	const state = replayRecord(played.record);
	const result = state.result;
	if (result === null) throw new Error(`hand ${played.handId} is not over`);
	const shown = visibleSeatsOf(played, state);
	const names = seatNames(played);
	const dealt = seatOrder(state);
	// Standard PHH player order starts at small blind (or button/SB in heads-up).
	const startIdx = dealt.indexOf(state.smallBlindSeat);
	const order = startIdx >= 0 ? [...dealt.slice(startIdx), ...dealt.slice(0, startIdx)] : dealt;
	const pIndex = new Map<number, number>(order.map((seat, i) => [seat, i + 1]));

	const antes = order.map((seat) =>
		state.posts
			.filter((p) => p.seat === seat && p.kind === 'ante')
			.reduce((sum, p) => sum + p.amount, 0)
	);
	const blinds = order.map((seat) =>
		state.posts
			.filter((p) => p.seat === seat && (p.kind === 'small_blind' || p.kind === 'big_blind'))
			.reduce((sum, p) => sum + p.amount, 0)
	);
	const stacks = order.map((seat) => state.startingStacks[seat] ?? 0);
	const players = order.map((seat) => seatName(names, seat));

	const actions: string[] = [];
	for (const seat of order) {
		const idx = pIndex.get(seat)!;
		const hole = state.holeCards[seat];
		const canSee = seat === viewerSeat || shown.has(seat);
		const cards = canSee && hole ? hole.map(cardStr).join('') : '????';
		actions.push(`d dh p${idx} ${cards}`);
	}

	const board = state.board.map(cardStr);
	const emitStreet = (street: number) => {
		for (const action of state.actions) {
			if (action.street !== street) continue;
			const idx = pIndex.get(action.seat);
			if (idx === undefined) continue;
			switch (action.kind) {
				case 'fold':
					actions.push(`p${idx} f`);
					break;
				case 'check':
				case 'call':
					actions.push(`p${idx} cc`);
					break;
				case 'bet':
				case 'raise':
					actions.push(`p${idx} cbr ${action.to}`);
					break;
			}
		}
	};

	emitStreet(PREFLOP);
	if (board.length >= 3) {
		actions.push(`d db ${board.slice(0, 3).join('')}`);
		emitStreet(FLOP);
	}
	if (board.length >= 4) {
		actions.push(`d db ${board[3]}`);
		emitStreet(TURN);
	}
	if (board.length >= 5) {
		actions.push(`d db ${board[4]}`);
		emitStreet(RIVER);
	}
	if (result.showdown) {
		for (const seat of order) {
			if (state.folded[seat]) continue;
			const idx = pIndex.get(seat)!;
			const hole = state.holeCards[seat];
			if (shown.has(seat) && hole) {
				actions.push(`p${idx} sm ${hole.map(cardStr).join('')}`);
			} else if (result.mucked.includes(seat)) {
				actions.push(`p${idx} sm`);
			}
		}
	}

	const stamp = utcStamp(played.at);
	const lines = [
		`variant = "NT"`,
		`ante_trimming_status = true`,
		`antes = [${antes.join(', ')}]`,
		`blinds_or_straddles = [${blinds.join(', ')}]`,
		`min_bet = ${state.config.bigBlind}`,
		`starting_stacks = [${stacks.join(', ')}]`,
		`actions = [${actions.map(tomlString).join(', ')}]`,
		`hand = ${played.handNo}`,
		`players = [${players.map(tomlString).join(', ')}]`,
		`table = ${tomlString(played.tableName)}`,
		`year = ${stamp.year}`,
		`month = ${stamp.month}`,
		`day = ${stamp.day}`,
		`time = ${tomlString(stamp.time)}`
	];
	return lines.join('\n') + '\n';
}

export interface ExportableHand {
	played: PlayedHand;
	viewerSeat: number;
	bookmark?: HandBookmark | null;
}

function detailWithBookmark(item: ExportableHand) {
	const detail = handDetail(item.played, item.viewerSeat);
	return item.bookmark
		? { ...detail, bookmark: { tags: [...item.bookmark.tags], note: item.bookmark.note } }
		: detail;
}

/** Export a single hand in the requested personal format. */
export function exportSingleHand(item: ExportableHand, format: ExportFormat): ExportFile {
	switch (format) {
		case 'pokerstars':
			return {
				contentType: 'text/plain; charset=utf-8',
				extension: 'txt',
				body: formatPokerStars(item.played, item.viewerSeat)
			};
		case 'phh':
			return {
				contentType: 'text/plain; charset=utf-8',
				extension: 'phh',
				body: formatPhh(item.played, item.viewerSeat)
			};
		case 'json':
			return {
				contentType: 'application/json; charset=utf-8',
				extension: 'json',
				body: JSON.stringify(detailWithBookmark(item), null, 2) + '\n'
			};
	}
}

/** Export a filtered batch of hands in the requested personal format. */
export function exportBatchHands(
	items: readonly ExportableHand[],
	format: ExportFormat,
	exportedAt: number
): ExportFile {
	switch (format) {
		case 'pokerstars':
			return {
				contentType: 'text/plain; charset=utf-8',
				extension: 'txt',
				body: items.map((item) => formatPokerStars(item.played, item.viewerSeat)).join('\n')
			};
		case 'phh':
			return {
				contentType: 'text/plain; charset=utf-8',
				extension: 'phhs',
				body: items
					.map((item) => `[hand_${item.played.handId}]\n${formatPhh(item.played, item.viewerSeat)}`)
					.join('\n')
			};
		case 'json':
			return {
				contentType: 'application/json; charset=utf-8',
				extension: 'json',
				body:
					JSON.stringify(
						{
							format: 'rivermind-hands-v1',
							exported_at: exportedAt,
							count: items.length,
							hands: items.map(detailWithBookmark)
						},
						null,
						2
					) + '\n'
			};
	}
}
