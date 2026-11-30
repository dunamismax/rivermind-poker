// The table's keys (P6.5), and voice's from P4C.6, as the settings list them. On the
// guest's turn F folds, C checks or calls, R bets or raises the amount the panel shows,
// and 1 to 5 pick its sizes. They never act while a field has the keyboard or with a
// modifier held, and the settings' “Keyboard shortcuts” turns them all off, voice's too.
// The iPhone app reads the same keys from a hardware keyboard (P5D.12).

export type TableKey = 'fold' | 'call' | 'raise' | { size: number };

export const SHORTCUTS: readonly { keys: string; text: string }[] = [
	{ keys: 'F', text: 'Fold' },
	{ keys: 'C', text: 'Check or call' },
	{ keys: 'R', text: 'Bet or raise the amount shown' },
	{ keys: '1 to 5', text: 'Choose a bet size: the minimum, ½ pot, ¾ pot, pot or all-in' },
	{ keys: 'M', text: 'Mute or unmute yourself in voice' },
	{ keys: 'D', text: 'Deafen or undeafen yourself in voice' },
	{ keys: 'V', text: 'Hold to talk, with push to talk on' }
];

/** What a key does on the guest's turn, or null. `key` is `KeyboardEvent.key`. */
export function tableKey(key: string): TableKey | null {
	const lower = key.toLowerCase();
	if (lower === 'f') return 'fold';
	if (lower === 'c') return 'call';
	if (lower === 'r') return 'raise';
	if (/^[1-5]$/.test(key)) return { size: Number(key) - 1 };
	return null;
}

/** Whether a key press belongs to a field or to the browser rather than to the table. */
export function ownKey(event: {
	target: EventTarget | null;
	ctrlKey: boolean;
	metaKey: boolean;
	altKey: boolean;
}): boolean {
	if (event.ctrlKey || event.metaKey || event.altKey) return true;
	const target = event.target as HTMLElement | null;
	if (!target || typeof target.tagName !== 'string') return false;
	if (target.isContentEditable) return true;
	const tag = target.tagName.toLowerCase();
	if (tag === 'textarea' || tag === 'select') return true;
	if (tag !== 'input') return false;
	const type = (target as HTMLInputElement).type;
	// A checkbox, a radio or a slider takes no letters, so the table's keys still work there.
	return !['checkbox', 'radio', 'range', 'button', 'submit'].includes(type);
}
