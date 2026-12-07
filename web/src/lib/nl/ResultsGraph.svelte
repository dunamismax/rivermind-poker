<script lang="ts">
	// What play has won, hand by hand (P11.3, P15.2): toggleable cumulative Net, All-in EV,
	// Showdown (blue) and Non-showdown (red) curves in chips or big blinds, drawn in SVG
	// from `graph.ts`. Pointer, touch and arrow keys scrub hand by hand with live readout.
	// Zero chart libraries and zero inline style attributes (Q-6, CSP).
	import { GRAPH_BB, GRAPH_CHIPS, GRAPH_TITLE } from './analytics.ts';
	import type { ExtendedGraphPoint } from './deep-analytics.ts';
	import {
		GRAPH_SERIES,
		GRAPH_SERIES_META,
		hasMultiSeriesData,
		multiGraphShape,
		multiPointText,
		nearestPoint,
		seriesValue,
		VIEW,
		type GraphKey,
		type GraphSeriesId
	} from './graph.ts';

	let { points }: { points: ExtendedGraphPoint[] } = $props();

	let key = $state<GraphKey>('net');
	let picked = $state<number | null>(null);
	let enabled = $state<Record<GraphSeriesId, boolean>>({
		net: true,
		ev: true,
		showdown: true,
		non_showdown: true
	});

	const multiAvailable = $derived(hasMultiSeriesData(points));
	const visibleSeries = $derived(
		multiAvailable
			? GRAPH_SERIES.filter((id) => enabled[id])
			: enabled.net
				? (['net'] as GraphSeriesId[])
				: []
	);
	const shape = $derived(multiGraphShape(points, key, visibleSeries));
	const last = $derived<ExtendedGraphPoint>(points.at(-1) ?? { hand: 0, net: 0, bb: 0 });
	const shown = $derived(picked === null ? last : (points[picked] ?? last));
	const pickedX = $derived(picked === null ? null : (shape.xs[picked] ?? null));
	const netUp = $derived(seriesValue(last, 'net', key) >= 0);

	// Draw secondary lines first and Net on top so the primary curve stays crisp.
	const drawOrder = $derived.by(() => {
		const order: GraphSeriesId[] = ['showdown', 'non_showdown', 'ev', 'net'];
		return order.filter((id) => visibleSeries.includes(id));
	});

	const readoutItems = $derived(
		visibleSeries.map((id) => {
			const val = seriesValue(shown, id, key);
			const rounded = Math.round(val * 10) / 10;
			const text =
				rounded > 0 ? `+${rounded.toLocaleString('en-US')}` : rounded.toLocaleString('en-US');
			return { id, label: GRAPH_SERIES_META[id].label, text, meta: GRAPH_SERIES_META[id] };
		})
	);

	function toggleSeries(id: GraphSeriesId) {
		enabled = { ...enabled, [id]: !enabled[id] };
	}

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

	function strokeOf(id: GraphSeriesId): string {
		if (id === 'net' && !multiAvailable) {
			return netUp ? 'stroke-green-light' : 'stroke-red-light';
		}
		return GRAPH_SERIES_META[id].strokeClass;
	}
</script>

<section class="results-graph ui-panel px-8 pt-6 pb-8 lt-600:px-4" aria-label={GRAPH_TITLE}>
	<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
		<h2 class="text-m text-gold text-shadow-ink">{GRAPH_TITLE}</h2>
		<div class="flex flex-wrap gap-2" role="group" aria-label="Show the graph in">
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

	{#if multiAvailable}
		<div class="series-toggles mb-4 flex flex-wrap gap-2" role="group" aria-label="Graph lines">
			{#each GRAPH_SERIES as id (id)}
				{@const meta = GRAPH_SERIES_META[id]}
				{@const on = enabled[id]}
				<button
					type="button"
					class={[
						'ui-btn small flex items-center gap-2 px-3',
						on ? 'outline-1 outline-gold text-paper' : 'text-haze'
					]}
					data-series={id}
					aria-pressed={on}
					onclick={() => toggleSeries(id)}
				>
					<span
						class={['inline-block size-4 shrink-0 rounded-full', on ? meta.dotClass : 'bg-dusk']}
						aria-hidden="true"
					></span>
					<span>{meta.label}</span>
				</button>
			{/each}
		</div>
	{/if}

	<!-- The graph takes the arrow keys to read it point by point (P6.6). -->
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<svg
		class="ui-inset block h-auto w-full touch-none focus-visible:outline-2 focus-visible:outline-gold"
		viewBox="0 0 {VIEW.width} {VIEW.height}"
		role="img"
		tabindex="0"
		aria-label="{GRAPH_TITLE}: {multiPointText(
			last,
			key,
			visibleSeries
		)}. Arrow keys read it hand by hand."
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
		{#if visibleSeries.includes('net')}
			<path
				class={netUp ? 'fill-green/15' : 'fill-red/15'}
				d={shape.curves.net.area}
				data-series-area="net"
			/>
		{/if}
		{#each drawOrder as id (id)}
			{@const curve = shape.curves[id]}
			{@const meta = GRAPH_SERIES_META[id]}
			<path
				class={strokeOf(id)}
				d={curve.line}
				fill="none"
				stroke-width={id === 'net' ? '2.5' : '2'}
				stroke-dasharray={meta.dashed ? '6 4' : undefined}
				stroke-linejoin="round"
				stroke-linecap="round"
				data-series-line={id}
			/>
		{/each}
		{#if picked !== null && pickedX !== null}
			<line
				class="stroke-gold"
				x1={pickedX}
				x2={pickedX}
				y1={VIEW.top}
				y2={VIEW.height - VIEW.bottom}
				stroke-width="1"
			/>
			{#each drawOrder as id (id)}
				{@const place = shape.curves[id].places[picked]}
				{#if place}
					<circle
						class={[
							'stroke-ink',
							id === 'net'
								? 'fill-green-light'
								: id === 'ev'
									? 'fill-gold'
									: id === 'showdown'
										? 'fill-blue-light'
										: 'fill-red-light'
						]}
						cx={place.x}
						cy={place.y}
						r={id === 'net' ? '5' : '4'}
						stroke-width="2"
						data-series-marker={id}
					/>
				{/if}
			{/each}
		{/if}
	</svg>

	<div class="mt-3 grid gap-2">
		<p class="readout text-s text-paper" aria-live="polite">
			{multiPointText(shown, key, visibleSeries)}
		</p>
		{#if multiAvailable && readoutItems.length > 0}
			<dl
				class="graph-tooltip flex flex-wrap gap-x-5 gap-y-1 text-xs text-paper-shade"
				aria-label="Selected hand breakdown"
			>
				{#each readoutItems as item (item.id)}
					<div class="flex items-center gap-2">
						<span
							class={['inline-block size-3 shrink-0 rounded-full', item.meta.dotClass]}
							aria-hidden="true"
						></span>
						<dt>{item.label}</dt>
						<dd class={item.meta.badgeClass}>{item.text}</dd>
					</div>
				{/each}
			</dl>
		{/if}
	</div>
</section>
