// The words for free play-chip reloads and the bankroll (P11.2), shown in the lobby
// and on the profile. Ported to the app as ReloadWords.swift; reload.spec.ts and
// ReloadWordsTests.swift hold both to the same sentences.
import type { Bankroll, ReloadOffer } from '../protocol-v2.ts';

const chips = (n: number) => n.toLocaleString('en-US');

/** The reloads' rules (`wallet.ts`), under the buttons. Play money only (D-1). */
export const RELOAD_HINT =
	'Free play chips: a daily bonus of 2,000, and a reload to 20,000 when you run out, three times a day. Nothing is ever bought.';

/** A reload's button. */
export function reloadButton(offer: ReloadOffer): string {
	return offer.kind === 'daily'
		? `Claim your daily ${chips(offer.amount)}`
		: `Reload ${chips(offer.amount)} chips`;
}

/** "5 h 20 min", "12 min" or "under a minute": how long until `at`, from `now` (seconds). */
export function waitFor(at: number, now: number): string {
	const minutes = Math.round((at - now) / 60);
	if (minutes <= 1) return 'under a minute';
	const hours = Math.floor(minutes / 60);
	const rest = minutes % 60;
	if (hours === 0) return `${rest} min`;
	return rest === 0 ? `${hours} h` : `${hours} h ${rest} min`;
}

/**
 * Why a reload cannot be claimed now, with how long to wait when that is a time; null
 * when it can. A bust reload that is not due because the player is not bust says nothing.
 */
export function reloadWait(offer: ReloadOffer, now: number): string | null {
	if (offer.available) return null;
	if (offer.kind === 'daily') {
		return offer.next_at === null ? null : `Next daily bonus in ${waitFor(offer.next_at, now)}.`;
	}
	if (offer.left === 0 && offer.next_at !== null) {
		return `No reloads left today; the next in ${waitFor(offer.next_at, now)}.`;
	}
	return null;
}

/** What play has won or lost, apart from the free chips. */
export function netLine(bankroll: Bankroll): string {
	if (bankroll.net > 0) return `Up ${chips(bankroll.net)} at the tables`;
	if (bankroll.net < 0) return `Down ${chips(-bankroll.net)} at the tables`;
	return 'Even at the tables';
}

/** The free chips so far, kept apart from what play won or lost. */
export function reloadedLine(bankroll: Bankroll): string {
	if (bankroll.reload_count === 0) return 'No free chips since your first 20,000.';
	const times = bankroll.reload_count === 1 ? 'once' : `${bankroll.reload_count} times`;
	return `${chips(bankroll.reloaded)} free chips since your first 20,000, reloaded ${times}.`;
}
