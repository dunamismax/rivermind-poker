// Crisp, CSP-compliant 3D seat nameplates packed into a single 1024x1024 dynamic
// CanvasTexture atlas (3x3 grid -> 1 draw call for all 9 seats, zero inline styles).
// Renders player name, honest Bot badge (D-7), stack, active bet pill, turn countdown
// bar, dealer indicator, reaction bubble, status tag, won banner, and voice speaking ring.

import { CanvasTexture, LinearFilter, SRGBColorSpace } from 'three/webgpu';
import type { SeatInfo, Turn } from '../../protocol-v2.ts';
import { botLabel, seatStatus } from '../faces.ts';
import { clockLeft } from '../layout.ts';
import type { SeatVoice } from '../voice.svelte.ts';

export interface NameplateEntry {
	seat: number;
	info: SeatInfo | null;
	emptyState: 'open' | 'mine' | 'held' | 'empty';
	me: boolean;
	button: boolean;
	acting: boolean;
	turn: Turn | null;
	now: number;
	won: number;
	reaction: string | null;
	relation: string;
	voice: SeatVoice | null;
}

const ATLAS_SIZE = 1024;
const COLS = 3;
const ROWS = 3;
const CELL_W = Math.floor(ATLAS_SIZE / COLS); // 341
const CELL_H = Math.floor(ATLAS_SIZE / ROWS); // 341

function roundRect(
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	w: number,
	h: number,
	r: number
): void {
	ctx.beginPath();
	ctx.roundRect(x, y, w, h, r);
}

function truncateText(ctx: CanvasRenderingContext2D, text: string, maxWidth: number): string {
	if (ctx.measureText(text).width <= maxWidth) return text;
	let out = text;
	while (out.length > 2 && ctx.measureText(`${out}…`).width > maxWidth) {
		out = out.slice(0, -1);
	}
	return `${out}…`;
}

export class SeatNameplateAtlas {
	readonly canvas: HTMLCanvasElement;
	readonly texture: CanvasTexture;
	readonly #ctx: CanvasRenderingContext2D;
	#lastKeys: string[] = Array.from({ length: 9 }, () => '');

	constructor() {
		this.canvas = document.createElement('canvas');
		this.canvas.width = ATLAS_SIZE;
		this.canvas.height = ATLAS_SIZE;
		const ctx = this.canvas.getContext('2d');
		if (!ctx) throw new Error('2D canvas unavailable for 3D seat nameplates');
		this.#ctx = ctx;

		this.texture = new CanvasTexture(this.canvas);
		this.texture.colorSpace = SRGBColorSpace;
		this.texture.minFilter = LinearFilter;
		this.texture.magFilter = LinearFilter;
		this.texture.generateMipmaps = false;
	}

	/** UV `[u0, v0, uScale, vScale]` in the 3x3 atlas for seat slot `slot` (`0..8`). */
	uvRect(slot: number): readonly [number, number, number, number] {
		const col = slot % COLS;
		const row = Math.floor(slot / COLS);
		// CanvasTexture has flipY = true by default -> OpenGL v=0 is bottom of canvas.
		const u0 = (col * CELL_W) / ATLAS_SIZE;
		const v0 = 1 - ((row + 1) * CELL_H) / ATLAS_SIZE;
		const uScale = CELL_W / ATLAS_SIZE;
		const vScale = CELL_H / ATLAS_SIZE;
		return [u0, v0, uScale, vScale];
	}

	/** Redraw only the cells whose visible state actually changed. */
	update(entries: readonly NameplateEntry[]): void {
		let dirty = false;
		for (let i = 0; i < 9; i++) {
			const entry = entries[i] ?? null;
			const key = this.#signature(entry);
			if (key === this.#lastKeys[i]) continue;
			this.#lastKeys[i] = key;
			this.#drawCell(i, entry);
			dirty = true;
		}
		if (dirty) this.texture.needsUpdate = true;
	}

	#signature(entry: NameplateEntry | null): string {
		if (!entry) return 'none';
		if (!entry.info) return `empty:${entry.emptyState}`;
		const clock = entry.acting && entry.turn ? clockLeft(entry.turn, entry.now) : null;
		const clockBucket = clock ? `${clock.bank ? 'b' : 'n'}:${Math.round(clock.fraction * 40)}` : '';
		return [
			entry.info.name,
			entry.info.kind,
			entry.info.bot ?? '',
			entry.info.stack,
			entry.info.bet,
			entry.info.folded ? 'f' : '',
			entry.info.all_in ? 'a' : '',
			entry.info.sitting_out ? 's' : '',
			entry.info.leaving ? 'l' : '',
			entry.info.connected ? 'c' : 'd',
			entry.me ? 'me' : '',
			entry.button ? 'D' : '',
			entry.acting ? 'act' : '',
			clockBucket,
			entry.won,
			entry.reaction ?? '',
			entry.relation,
			entry.voice ? `${entry.voice.state}:${entry.voice.speaking ? 1 : 0}` : ''
		].join('|');
	}

	#drawCell(slot: number, entry: NameplateEntry | null): void {
		const ctx = this.#ctx;
		const col = slot % COLS;
		const row = Math.floor(slot / COLS);
		const ox = col * CELL_W;
		const oy = row * CELL_H;

		ctx.clearRect(ox, oy, CELL_W, CELL_H);
		if (!entry) return;

		ctx.save();
		ctx.translate(ox, oy);

		// Empty seat badge
		if (!entry.info) {
			if (entry.emptyState !== 'empty') {
				const isOpen = entry.emptyState === 'open';
				roundRect(ctx, 56, 150, CELL_W - 112, 58, 14);
				ctx.fillStyle = isOpen ? 'rgba(12, 13, 21, 0.86)' : 'rgba(12, 13, 21, 0.72)';
				ctx.fill();
				ctx.lineWidth = 3;
				ctx.setLineDash([8, 6]);
				ctx.strokeStyle = isOpen ? '#f0bd4f' : '#e8923a';
				ctx.stroke();
				ctx.setLineDash([]);
				ctx.font = '600 22px system-ui, -apple-system, sans-serif';
				ctx.textAlign = 'center';
				ctx.textBaseline = 'middle';
				ctx.fillStyle = isOpen ? '#ffdc8a' : '#e8923a';
				const label =
					entry.emptyState === 'open'
						? 'Sit here'
						: entry.emptyState === 'mine'
							? 'Held for you'
							: 'Held';
				ctx.fillText(label, CELL_W / 2, 179);
			}
			ctx.restore();
			return;
		}

		const info = entry.info;
		const dim = info.folded || info.sitting_out;
		const plateX = 20;
		const plateY = 114;
		const plateW = CELL_W - 40;
		const plateH = 116;

		// Reaction bubble or +Won banner above plate
		if (entry.won > 0) {
			roundRect(ctx, 90, 44, CELL_W - 180, 52, 26);
			ctx.fillStyle = 'rgba(10, 12, 17, 0.94)';
			ctx.fill();
			ctx.lineWidth = 3;
			ctx.strokeStyle = '#f0bd4f';
			ctx.stroke();
			ctx.font = '700 30px system-ui, -apple-system, sans-serif';
			ctx.textAlign = 'center';
			ctx.textBaseline = 'middle';
			ctx.fillStyle = '#ffdc8a';
			ctx.fillText(`+${entry.won}`, CELL_W / 2, 70);
		} else if (entry.reaction) {
			roundRect(ctx, 48, 48, CELL_W - 96, 48, 18);
			ctx.fillStyle = '#eceff4';
			ctx.fill();
			ctx.font = '600 22px system-ui, -apple-system, sans-serif';
			ctx.textAlign = 'center';
			ctx.textBaseline = 'middle';
			ctx.fillStyle = '#0a0c11';
			ctx.fillText(truncateText(ctx, entry.reaction, CELL_W - 120), CELL_W / 2, 72);
		}

		// Speaking glow ring around plate
		if (entry.voice?.speaking) {
			roundRect(ctx, plateX - 6, plateY - 6, plateW + 12, plateH + 12, 22);
			ctx.lineWidth = 5;
			ctx.strokeStyle = '#7fd9a2';
			ctx.stroke();
		}

		// Main dark cardroom plate matching kit.css ui-panel / ui-gold / ui-glow
		roundRect(ctx, plateX, plateY, plateW, plateH, 18);
		ctx.fillStyle = dim ? 'rgba(17, 20, 27, 0.78)' : 'rgba(17, 20, 27, 0.94)';
		ctx.fill();
		ctx.lineWidth = entry.acting ? 4.5 : entry.me ? 3.5 : 2.5;
		ctx.strokeStyle = entry.acting ? '#ffdc8a' : entry.me ? '#f0bd4f' : dim ? '#353943' : '#687186';
		ctx.stroke();

		// Name line
		ctx.font = '600 26px system-ui, -apple-system, sans-serif';
		ctx.textAlign = 'left';
		ctx.textBaseline = 'middle';
		ctx.fillStyle = dim ? '#a1a9ba' : entry.me ? '#f0bd4f' : '#eceff4';
		const nameText = truncateText(ctx, info.name, plateW - 36);
		ctx.fillText(nameText, plateX + 18, plateY + 34);

		// Stack line with gold chip dot
		ctx.beginPath();
		ctx.arc(plateX + 27, plateY + 78, 9, 0, Math.PI * 2);
		ctx.fillStyle = '#f0bd4f';
		ctx.fill();
		ctx.font = '700 28px ui-monospace, SFMono-Regular, Menlo, monospace';
		ctx.fillStyle = dim ? '#a1a9ba' : '#ffdc8a';
		ctx.fillText(String(info.stack), plateX + 46, plateY + 79);

		// Voice state indicator on right of stack row
		if (entry.voice) {
			ctx.font = '600 18px system-ui, -apple-system, sans-serif';
			ctx.textAlign = 'right';
			ctx.fillStyle = entry.voice.speaking
				? '#7fd9a2'
				: entry.voice.state === 'talking'
					? '#cdd3de'
					: '#a1a9ba';
			const vLabel = entry.voice.speaking
				? 'Speaking'
				: entry.voice.state === 'talking'
					? 'Mic on'
					: entry.voice.state === 'listening'
						? 'Listening'
						: entry.voice.state === 'muted'
							? 'Muted'
							: entry.voice.state === 'deafened'
								? 'Deafened'
								: '';
			if (vLabel) ctx.fillText(vLabel, plateX + plateW - 18, plateY + 79);
		}

		// Turn countdown bar along bottom of plate
		const clock = entry.acting && entry.turn ? clockLeft(entry.turn, entry.now) : null;
		if (clock) {
			const barX = plateX + 14;
			const barY = plateY + plateH - 12;
			const barW = plateW - 28;
			roundRect(ctx, barX, barY, barW, 6, 3);
			ctx.fillStyle = '#0a0c11';
			ctx.fill();
			roundRect(ctx, barX, barY, Math.max(8, barW * clock.fraction), 6, 3);
			ctx.fillStyle = clock.bank ? '#ff8f86' : clock.fraction < 0.3 ? '#e8923a' : '#7fd9a2';
			ctx.fill();
		}

		// Bottom tags row: honest Bot badge (D-7), status (Folded/All-in/etc.), Bet badge
		const pills: { text: string; bg: string; fg: string }[] = [];
		if (info.kind === 'bot') {
			const kindText = !info.name.startsWith(botLabel(info.bot))
				? `Bot · ${botLabel(info.bot)}`
				: 'Bot';
			pills.push({ text: kindText, bg: '#0a0c11', fg: '#b0a1f5' });
		}
		const status = seatStatus(info);
		if (status) {
			pills.push({
				text: status,
				bg: status === 'All-in' ? '#35161a' : '#0a0c11',
				fg: status === 'All-in' ? '#ff8f86' : '#cdd3de'
			});
		}
		if (entry.relation) {
			pills.push({ text: entry.relation, bg: '#35161a', fg: '#ff8f86' });
		}
		if (info.bet > 0 && entry.won === 0) {
			pills.push({ text: `Bet ${info.bet}`, bg: '#181c25', fg: '#ffdc8a' });
		}

		if (pills.length > 0) {
			ctx.font = '600 20px system-ui, -apple-system, sans-serif';
			const widths = pills.map((p) => ctx.measureText(p.text).width + 24);
			const gap = 8;
			const totalW = widths.reduce((a, b) => a + b, 0) + gap * (pills.length - 1);
			let px = Math.max(12, (CELL_W - totalW) / 2);
			const py = plateY + plateH + 14;
			for (let idx = 0; idx < pills.length; idx++) {
				const p = pills[idx];
				const w = Math.min(widths[idx], CELL_W - 24);
				roundRect(ctx, px, py, w, 34, 8);
				ctx.fillStyle = p.bg;
				ctx.fill();
				ctx.lineWidth = 1.5;
				ctx.strokeStyle = '#353943';
				ctx.stroke();
				ctx.textAlign = 'center';
				ctx.textBaseline = 'middle';
				ctx.fillStyle = p.fg;
				ctx.fillText(truncateText(ctx, p.text, w - 12), px + w / 2, py + 17);
				px += w + gap;
			}
		}

		ctx.restore();
	}

	dispose(): void {
		this.texture.dispose();
	}
}
