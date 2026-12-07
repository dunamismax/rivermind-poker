// The bankroll graph's geometry (P11.3, expanded P15.2): cumulative Net, All-in EV,
// Showdown (blue) and Non-showdown (red) curves as SVG paths in a fixed view box, drawn
// by `ResultsGraph.svelte` with no inline style attribute (the CSP allows neither inline).
import type { GraphPoint } from '../protocol-v2.ts';
import type { ExtendedGraphPoint } from './deep-analytics.ts';

export type GraphKey = 'net' | 'bb';

export const GRAPH_SERIES = ['net', 'ev', 'showdown', 'non_showdown'] as const;
export type GraphSeriesId = (typeof GRAPH_SERIES)[number];

export interface GraphSeriesMeta {
	id: GraphSeriesId;
	label: string;
	shortLabel: string;
	strokeClass: string;
	dotClass: string;
	badgeClass: string;
	dashed?: boolean;
}

export const GRAPH_SERIES_META: Readonly<Record<GraphSeriesId, GraphSeriesMeta>> = {
	net: {
		id: 'net',
		label: 'Net',
		shortLabel: 'Net',
		strokeClass: 'stroke-green-light',
		dotClass: 'bg-green-light',
		badgeClass: 'text-green-light'
	},
	ev: {
		id: 'ev',
		label: 'All-in EV',
		shortLabel: 'All-in EV',
		strokeClass: 'stroke-gold',
		dotClass: 'bg-gold',
		badgeClass: 'text-gold',
		dashed: true
	},
	showdown: {
		id: 'showdown',
		label: 'Showdown',
		shortLabel: 'Showdown',
		strokeClass: 'stroke-blue-light',
		dotClass: 'bg-blue-light',
		badgeClass: 'text-blue-light'
	},
	non_showdown: {
		id: 'non_showdown',
		label: 'Non-showdown',
		shortLabel: 'Non-showdown',
		strokeClass: 'stroke-red-light',
		dotClass: 'bg-red-light',
		badgeClass: 'text-red-light'
	}
};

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

export interface SeriesCurve {
	id: GraphSeriesId;
	line: string;
	area: string;
	places: { x: number; y: number }[];
}

export interface MultiGraphShape {
	zero: number;
	values: Tick[];
	hands: Tick[];
	/** X coordinates for each hand point (shared across all series). */
	xs: number[];
	curves: Record<GraphSeriesId, SeriesCurve>;
}

const fmt = (n: number) => n.toLocaleString('en-US');
const signed = (n: number) => {
	const rounded = Math.round(n * 10) / 10;
	return rounded > 0 ? `+${fmt(rounded)}` : fmt(rounded);
};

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

/** Read a single series's value from an extended graph point, falling back gracefully. */
export function seriesValue(
	point: ExtendedGraphPoint,
	series: GraphSeriesId,
	key: GraphKey
): number {
	if (series === 'net') return point[key];
	if (series === 'ev') {
		return key === 'net' ? (point.ev_net ?? point.net) : (point.ev_bb ?? point.bb);
	}
	if (series === 'showdown') {
		return key === 'net' ? (point.showdown_net ?? 0) : (point.showdown_bb ?? 0);
	}
	return key === 'net' ? (point.non_showdown_net ?? 0) : (point.non_showdown_bb ?? 0);
}

/** Whether the graph points include P15.2 EV/showdown/non-showdown fields. */
export function hasMultiSeriesData(points: readonly ExtendedGraphPoint[]): boolean {
	return points.some(
		(p) =>
			p.ev_net !== undefined || p.showdown_net !== undefined || p.non_showdown_net !== undefined
	);
}

export function graphShape(points: readonly GraphPoint[], key: GraphKey): GraphShape {
	const multi = multiGraphShape(points, key, ['net']);
	const net = multi.curves.net;
	return {
		line: net.line,
		area: net.area,
		zero: multi.zero,
		values: multi.values,
		hands: multi.hands,
		places: net.places
	};
}

/** Compute shared-axis SVG curves for all toggled-on series (P15.2). */
export function multiGraphShape(
	points: readonly ExtendedGraphPoint[],
	key: GraphKey,
	active: readonly GraphSeriesId[]
): MultiGraphShape {
	const plotW = VIEW.width - VIEW.left - VIEW.right;
	const plotH = VIEW.height - VIEW.top - VIEW.bottom;
	const domainSeries: readonly GraphSeriesId[] = active.length > 0 ? active : ['net'];
	let low = 0;
	let high = 0;
	for (const point of points) {
		for (const id of domainSeries) {
			const val = seriesValue(point, id, key);
			if (val < low) low = val;
			if (val > high) high = val;
		}
	}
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
	const zero = y(0);
	const xs = points.map((p) => x(p.hand));

	const buildCurve = (id: GraphSeriesId): SeriesCurve => {
		const places = points.map((p, idx) => ({ x: xs[idx], y: y(seriesValue(p, id, key)) }));
		const line = places.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x} ${p.y}`).join(' ');
		const area = places.length
			? `${line} L${places.at(-1)!.x} ${zero} L${places[0].x} ${zero} Z`
			: '';
		return { id, line, area, places };
	};

	const curves: Record<GraphSeriesId, SeriesCurve> = {
		net: buildCurve('net'),
		ev: buildCurve('ev'),
		showdown: buildCurve('showdown'),
		non_showdown: buildCurve('non_showdown')
	};

	const valueTicks: Tick[] = [];
	for (let v = high; v >= low - step / 2; v -= step) {
		const value = Math.round(v / step) * step;
		valueTicks.push({ at: y(value), label: value > 0 ? `+${fmt(value)}` : fmt(value) });
	}
	const handStep = niceStep(lastHand, 4);
	const handTicks: Tick[] = [];
	for (let h = 0; h <= lastHand; h += handStep) handTicks.push({ at: x(h), label: fmt(h) });
	return { zero, values: valueTicks, hands: handTicks, xs, curves };
}

/** The point nearest a place across the plot, as a fraction of the view box's width. */
export function nearestPoint(
	shape: Pick<GraphShape, 'places'> | Pick<MultiGraphShape, 'xs'>,
	fraction: number
): number {
	const at = fraction * VIEW.width;
	const xs = 'xs' in shape ? shape.xs : shape.places.map((p) => p.x);
	let best = 0;
	xs.forEach((px, i) => {
		if (Math.abs(px - at) < Math.abs(xs[best] - at)) best = i;
	});
	return best;
}

/** A point in words, for the readout and a screen reader. */
export function pointText(point: GraphPoint, key: GraphKey): string {
	const value = point[key];
	const s = value > 0 ? `+${fmt(value)}` : fmt(value);
	return `After ${fmt(point.hand)} hand${point.hand === 1 ? '' : 's'}: ${s} ${key === 'net' ? 'chips' : 'big blinds'}`;
}

/** Multi-series readout keeping the exact `pointText` prefix when Net is shown (P15.2). */
export function multiPointText(
	point: ExtendedGraphPoint,
	key: GraphKey,
	active: readonly GraphSeriesId[]
): string {
	const unit = key === 'net' ? 'chips' : 'big blinds';
	const head = `After ${fmt(point.hand)} hand${point.hand === 1 ? '' : 's'}:`;
	if (active.length === 0) return `${head} no lines selected`;
	const parts: string[] = [];
	if (active.includes('net')) {
		const val = seriesValue(point, 'net', key);
		parts.push(`${val > 0 ? `+${fmt(val)}` : fmt(val)} ${unit}`);
	}
	for (const id of GRAPH_SERIES) {
		if (id === 'net' || !active.includes(id)) continue;
		const val = seriesValue(point, id, key);
		parts.push(`${GRAPH_SERIES_META[id].shortLabel} ${signed(val)}`);
	}
	return `${head} ${parts.join(' · ')}`;
}
