// The bankroll graph's geometry (P11.3): cumulative results as SVG paths in a fixed view
// box, drawn by `ResultsGraph.svelte` with no script but the page's own and no style
// attribute (the CSP allows neither inline), so everything is a path or a coordinate.
import type { GraphPoint } from '../protocol-v2.ts';

export type GraphKey = 'net' | 'bb';

export const VIEW = { width: 640, height: 260, left: 64, right: 12, top: 14, bottom: 30 } as const;

export interface Tick {
	/** Where it stands in the view box. */
	at: number;
	label: string;
}

export interface GraphShape {
	/** The line through every point. */
	line: string;
	/** The line closed down to zero, for the shading under it. */
	area: string;
	/** Where zero is, across the plot. */
	zero: number;
	/** The value axis's marks, top to bottom, and the hands axis's, left to right. */
	values: Tick[];
	hands: Tick[];
	/** Each point's place, for the readout under the pointer. */
	places: { x: number; y: number }[];
}

const fmt = (n: number) => n.toLocaleString('en-US');

/** A round step for about `count` marks over `span`: 1, 2 or 5 times a power of ten. */
export function niceStep(span: number, count: number): number {
	if (span <= 0) return 1;
	const raw = span / count;
	const power = 10 ** Math.floor(Math.log10(raw));
	const scaled = raw / power;
	const factor = scaled <= 1 ? 1 : scaled <= 2 ? 2 : scaled <= 5 ? 5 : 10;
	return factor * power;
}

const round = (n: number) => Math.round(n * 10) / 10;

export function graphShape(points: readonly GraphPoint[], key: GraphKey): GraphShape {
	const plotW = VIEW.width - VIEW.left - VIEW.right;
	const plotH = VIEW.height - VIEW.top - VIEW.bottom;
	const values = points.map((p) => p[key]);
	let low = Math.min(0, ...values);
	let high = Math.max(0, ...values);
	if (high === low) {
		high += 1;
		low -= 1;
	}
	const step = niceStep(high - low, 4);
	low = Math.floor(low / step) * step;
	high = Math.ceil(high / step) * step;
	const lastHand = Math.max(1, points.at(-1)?.hand ?? 1);
	const x = (hand: number) => round(VIEW.left + (hand / lastHand) * plotW);
	const y = (value: number) => round(VIEW.top + ((high - value) / (high - low)) * plotH);
	const places = points.map((p) => ({ x: x(p.hand), y: y(p[key]) }));
	const line = places.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x} ${p.y}`).join(' ');
	const zero = y(0);
	const area = places.length
		? `${line} L${places.at(-1)!.x} ${zero} L${places[0].x} ${zero} Z`
		: '';
	const valueTicks: Tick[] = [];
	for (let v = high; v >= low - step / 2; v -= step) {
		const value = Math.round(v / step) * step;
		valueTicks.push({ at: y(value), label: value > 0 ? `+${fmt(value)}` : fmt(value) });
	}
	const handStep = niceStep(lastHand, 4);
	const handTicks: Tick[] = [];
	for (let h = 0; h <= lastHand; h += handStep) handTicks.push({ at: x(h), label: fmt(h) });
	return { line, area, zero, values: valueTicks, hands: handTicks, places };
}

/** The point nearest a place across the plot, as a fraction of the view box's width. */
export function nearestPoint(shape: GraphShape, fraction: number): number {
	const at = fraction * VIEW.width;
	let best = 0;
	shape.places.forEach((p, i) => {
		if (Math.abs(p.x - at) < Math.abs(shape.places[best].x - at)) best = i;
	});
	return best;
}

/** A point in words, for the readout and a screen reader. */
export function pointText(point: GraphPoint, key: GraphKey): string {
	const value = point[key];
	const signed = value > 0 ? `+${fmt(value)}` : fmt(value);
	return `After ${fmt(point.hand)} hand${point.hand === 1 ? '' : 's'}: ${signed} ${key === 'net' ? 'chips' : 'big blinds'}`;
}
