<script lang="ts">
	// What play has won, hand by hand (P11.3): cumulative chips or big blinds, drawn in SVG
	// from `graph.ts`. The pointer, a finger or the arrow keys pick a point, which the line
	// under the graph reads out. No chart library and nothing inline (Q-6, the CSP).
	import type { GraphPoint } from '#lib/protocol-v2.ts';
	import { GRAPH_BB, GRAPH_CHIPS, GRAPH_TITLE } from './analytics.ts';
	import { graphShape, nearestPoint, pointText, VIEW, type GraphKey } from './graph.ts';

	let { points }: { points: GraphPoint[] } = $props();

	let key = $state<GraphKey>('net');
	let picked = $state<number | null>(null);
	const shape = $derived(graphShape(points, key));
	const last = $derived(points.at(-1) ?? { hand: 0, net: 0, bb: 0 });
	const shown = $derived(picked === null ? last : (points[picked] ?? last));
	const marker = $derived(picked === null ? null : shape.places[picked]);
	const up = $derived(last[key] >= 0);

	function pick(event: PointerEvent) {
		const box = (event.currentTarget as SVGSVGElement).getBoundingClientRect();
		if (box.width === 0) return;
		picked = nearestPoint(shape, (event.clientX - box.left) / box.width);
	}

	function step(event: KeyboardEvent) {
		const n = points.length;
		if (!n) return;
		const at = picked ?? n - 1;
		const moves: Record<string, number> = {
			ArrowLeft: Math.max(0, at - 1),
			ArrowRight: Math.min(n - 1, at + 1),
			Home: 0,
			End: n - 1
		};
		if (event.key in moves) {
			event.preventDefault();
			picked = moves[event.key];
		} else if (event.key === 'Escape') {
			picked = null;
		}
	}
</script>

<section class="results-graph ui-panel px-8 pt-6 pb-8 lt-600:px-4" aria-label={GRAPH_TITLE}>
	<div class="mb-4 flex flex-wrap items-center justify-between gap-4">
		<h2 class="text-m text-gold text-shadow-ink">{GRAPH_TITLE}</h2>
		<div class="flex gap-3" role="group" aria-label="Show the graph in">
			<button
				type="button"
				class="ui-btn small"
				aria-pressed={key === 'net'}
				onclick={() => (key = 'net')}
			>
				{GRAPH_CHIPS}
			</button>
			<button
				type="button"
				class="ui-btn small"
				aria-pressed={key === 'bb'}
				onclick={() => (key = 'bb')}
			>
				{GRAPH_BB}
			</button>
		</div>
	</div>
	<!-- The graph takes the arrow keys to read it point by point (P6.6). -->
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<svg
		class="ui-inset block h-auto w-full touch-none focus-visible:outline-2 focus-visible:outline-gold"
		viewBox="0 0 {VIEW.width} {VIEW.height}"
		role="img"
		tabindex="0"
		aria-label="{GRAPH_TITLE}: {pointText(last, key)}. Arrow keys read it hand by hand."
		onpointermove={pick}
		onpointerdown={pick}
		onpointerleave={(e) => {
			if (e.pointerType === 'mouse') picked = null;
		}}
		onkeydown={step}
		onblur={() => (picked = null)}
	>
		{#each shape.values as tick (tick.label)}
			<line
				class="stroke-slate"
				x1={VIEW.left}
				x2={VIEW.width - VIEW.right}
				y1={tick.at}
				y2={tick.at}
				stroke-width="1"
			/>
			<text class="fill-haze text-[11px]" x={VIEW.left - 8} y={tick.at + 4} text-anchor="end">
				{tick.label}
			</text>
		{/each}
		{#each shape.hands as tick (tick.label)}
			<text class="fill-haze text-[11px]" x={tick.at} y={VIEW.height - 10} text-anchor="middle">
				{tick.label}
			</text>
		{/each}
		<line
			class="stroke-dusk"
			x1={VIEW.left}
			x2={VIEW.width - VIEW.right}
			y1={shape.zero}
			y2={shape.zero}
			stroke-width="1.5"
		/>
		<path class={up ? 'fill-green/15' : 'fill-red/15'} d={shape.area} />
		<path
			class={up ? 'stroke-green-light' : 'stroke-red-light'}
			d={shape.line}
			fill="none"
			stroke-width="2.5"
			stroke-linejoin="round"
			stroke-linecap="round"
		/>
		{#if marker}
			<line
				class="stroke-gold"
				x1={marker.x}
				x2={marker.x}
				y1={VIEW.top}
				y2={VIEW.height - VIEW.bottom}
				stroke-width="1"
			/>
			<circle class="fill-gold stroke-ink" cx={marker.x} cy={marker.y} r="5" stroke-width="2" />
		{/if}
	</svg>
	<p class="readout mt-3 text-s text-paper" aria-live="polite">{pointText(shown, key)}</p>
</section>
