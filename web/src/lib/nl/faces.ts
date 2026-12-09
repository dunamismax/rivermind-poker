// Who sits where: each seat's avatar and the label every bot wears (D-7).

import type { BotChampion, SeatInfo } from '../protocol-v2.ts';

const BOT_LABELS: Record<string, string> = {
	heuristic: 'RiverMind Easy',
	medium: 'RiverMind Medium',
	hard: 'RiverMind Hard',
	lifelike: 'Lifelike',
	random: 'Random',
	calling_station: 'Calling'
};

const BOT_AVATARS: Record<string, string> = {
	heuristic: 'avatar-heuristic',
	medium: 'avatar-medium',
	hard: 'avatar-hard',
	lifelike: 'avatar-lifelike',
	random: 'avatar-random',
	calling_station: 'avatar-calling-station'
};

export const PERSON_AVATARS = 6;

/** A win rate in big blinds per 100 hands, signed. */
export function winRate(value: number): string {
	return `${value >= 0 ? '+' : '−'}${Math.abs(value).toFixed(1)}`;
}

/**
 * A trained bot's published evaluation in a sentence or two (D-7): its result against
 * RiverMind Easy, and, where it was also measured against RiverMind Hard, that result
 * too. Two bots can win the same from Easy and be far apart from each other, so the
 * second sentence is what tells Medium, Hard and Lifelike apart. That opponent was
 * Hard's model playing alone, without the search it adds at some tables, and the
 * sentence says so.
 */
export function championLine(champion: BotChampion): string {
	const easy = champion.results.find((r) => r.opponent === 'heuristic') ?? champion.results[0];
	if (!easy) return '';
	const [low, high] = easy.ci95;
	const first =
		`Over ${easy.hands.toLocaleString('en-US')} hands it won ${winRate(easy.bb_per_100)} big blinds ` +
		`per 100 hands against ${easy.label} (95% interval ${winRate(low)} to ${winRate(high)}).`;
	const hard = champion.results.find((r) => r.opponent === 'hard');
	if (!hard || hard === easy) return first;
	return (
		`${first} Against ${hard.label}’s model alone it ${hard.bb_per_100 >= 0 ? 'won' : 'lost'} ` +
		`${Math.abs(hard.bb_per_100).toFixed(1)} (${winRate(hard.ci95[0])} to ${winRate(hard.ci95[1])}).`
	);
}

/** The table sizes a trained bot plays, as its note says them: "Two seats only." or "2 to 6 seats." */
export function seatsNote(seats: readonly number[]): string {
	if (seats.length === 1) return seats[0] === 2 ? 'Two seats only.' : `${seats[0]} seats only.`;
	const run = seats.every((n, i) => i === 0 || n === seats[i - 1] + 1);
	return `${run ? `${seats[0]} to ${seats[seats.length - 1]}` : seats.join(', ')} seats.`;
}

export function botLabel(kind: string | null): string {
	if (!kind) return 'Bot';
	return BOT_LABELS[kind] ?? kind.replace(/_/g, ' ');
}

/**
 * A bot's name for a phone's pod, which has room for about eight letters: the part
 * that tells it from the others. "RiverMind Easy 4" is "Easy 4" there and "Calling
 * bot 2" is "Calling 2", under the "Bot" tag every bot wears (D-7). Each part says
 * whether a pod shows it; together they are the whole name. The `house` part is the
 * site's own name, which no seat has room for beside the rest: a wide seat cut
 * "RiverMind Easy 4" off before the number that tells nine of them apart.
 */
export function podName(name: string): { text: string; pod: boolean; house?: boolean }[] {
	const match = /^(RiverMind )?(.+?)( bot)?( \d+)?$/.exec(name);
	if (!match) return [{ text: name, pod: true }];
	const [, house = '', core, bot = '', number = ''] = match;
	return [
		{ text: house, pod: false, house: true },
		{ text: core, pod: true },
		{ text: bot, pod: false },
		{ text: number, pod: true }
	].filter((part) => part.text !== '');
}

/** A stable pick from the six people for a name, so a player keeps a face. */
export function personAvatar(name: string): number {
	let hash = 0;
	for (const ch of name) hash = (hash * 31 + (ch.codePointAt(0) ?? 0)) >>> 0;
	return hash % PERSON_AVATARS;
}

export function avatarClass(seat: { kind: string; bot: string | null; name: string }): string {
	if (seat.kind === 'bot') return BOT_AVATARS[seat.bot ?? ''] ?? 'avatar-bot';
	return `avatar-person-${personAvatar(seat.name)}`;
}

/** Avatar sprite class, honouring a human player's chosen hand-drawn avatar when set (P13.2). */
export function seatAvatarClass(
	seat: { kind: string; bot: string | null; name: string },
	chosenAvatar: number | null = null
): string {
	if (
		seat.kind === 'human' &&
		chosenAvatar !== null &&
		Number.isInteger(chosenAvatar) &&
		chosenAvatar >= 0 &&
		chosenAvatar < PERSON_AVATARS
	) {
		return `avatar-person-${chosenAvatar}`;
	}
	return avatarClass(seat);
}

/** A chip color for a bet, by its size in big blinds. */
export function chipFor(amount: number, bigBlind: number): string {
	const blinds = amount / Math.max(1, bigBlind);
	if (blinds < 1) return 'chip-white';
	if (blinds < 3) return 'chip-red';
	if (blinds < 10) return 'chip-blue';
	if (blinds < 25) return 'chip-green';
	if (blinds < 60) return 'chip-black';
	return 'chip-violet';
}

/** The word under a seat's name for how it stands in the hand, or '' for none. */
export function seatStatus(info: SeatInfo): string {
	if (info.leaving) return 'Leaving';
	if (info.sitting_out) return 'Sitting out';
	if (info.folded) return 'Folded';
	if (info.all_in) return 'All-in';
	if (info.mucked) return 'Mucked';
	if (!info.connected && info.kind === 'human') return 'Away';
	return '';
}

/** A seat's name for assistive technology: "Your seat: Ann", "Seat 3: Easy 2 (bot)". */
export function seatLabel(info: SeatInfo, me: boolean): string {
	return `${me ? 'Your seat' : `Seat ${info.seat + 1}`}: ${info.name}${info.kind === 'bot' ? ' (bot)' : ''}`;
}
