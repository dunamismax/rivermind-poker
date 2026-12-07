<script lang="ts">
	// Interactive 13x13 postflop range-matrix heatmap (P15.3):
	// displays feltprep-engine solver frequencies, EV (BB & chips) and equity per
	// hand class using palette-only Tailwind classes (zero inline styles, WCAG 2.2 AA
	// contrast, responsive down to 375px phones with zero horizontal overflow).
	import { formatProb } from './coach.ts';
	import {
		dominantMatrixAction,
		formatSignedBb,
		formatSignedChips,
		MATRIX_LEGEND_ITEMS,
		matrixCellSummary,
		matrixCellTone,
		type CoachActionSummary,
		type RangeMatrixCell
	} from './coach-studio.ts';

	let {
		cells,
		actions,
		heroHandClass = null,
		compact = false
	}: {
		cells: readonly RangeMatrixCell[];
		actions: readonly CoachActionSummary[];
		heroHandClass?: string | null;
		compact?: boolean;
	} = $props();

	/** Sorted row-major 13x13 grid (169 cells). */
	const ordered = $derived([...cells].sort((a, b) => a.row - b.row || a.col - b.col));

	/** Currently inspected cell (hover, focus, or tap); defaults to hero's hand class or first in-range cell. */
	let pickedLabel = $state<string | null>(null);

	const activeCell = $derived.by((): RangeMatrixCell | null => {
		if (pickedLabel) {
			const found = ordered.find((c) => c.label === pickedLabel);
			if (found) return found;
		}
		if (heroHandClass) {
			const hero = ordered.find((c) => c.label === heroHandClass);
			if (hero) return hero;
		}
		return ordered.find((c) => c.reach > 0.001 && c.combo_count > 0) ?? ordered[0] ?? null;
	});

	const activeBreakdown = $derived.by(() => {
		if (!activeCell || !activeCell.action_freqs) return [];
		return actions
			.map((act, idx) => ({
				action: act,
				freq: activeCell.action_freqs?.[idx] ?? 0
			}))
			.filter((entry) => entry.freq >= 0.005)
			.sort((a, b) => b.freq - a.freq);
	});
</script>

<div class="range-matrix grid min-w-0 gap-2" role="group" aria-label="13 by 13 range matrix">
	<div class="overflow-x-auto rounded-[6px] bg-ink p-1">
		<div
			class="grid min-w-[324px] grid-cols-[repeat(13,minmax(24px,1fr))] gap-[1px]"
			role="group"
			aria-label="Solver range strategy by hand class"
		>
			{#each ordered as cell (`${cell.row}:${cell.col}`)}
				{@const dom = dominantMatrixAction(cell, actions)}
				{@const isHero = heroHandClass !== null && cell.label === heroHandClass}
				{@const isSelected = activeCell?.label === cell.label}
				{@const summary = matrixCellSummary(cell, actions)}
				<button
					type="button"
					class={[
						'matrix-cell flex min-h-12 min-w-12 cursor-pointer items-center justify-center rounded-[3px] border text-center text-[10px] leading-none',
						compact ? 'h-12' : 'h-13',
						matrixCellTone(dom.category),
						isHero && '[box-shadow:inset_0_0_0_2px_var(--color-gold-light)] font-[700]',
						isSelected && 'outline-2 outline-offset-1 outline-paper'
					]}
					data-hand-class={cell.label}
					data-hero-cell={isHero ? 'true' : undefined}
					aria-label={summary}
					aria-pressed={isSelected}
					title={summary}
					onmouseenter={() => (pickedLabel = cell.label)}
					onfocus={() => (pickedLabel = cell.label)}
					onclick={() => (pickedLabel = cell.label)}
				>
					<span class="truncate">{cell.label}</span>
				</button>
			{/each}
		</div>
	</div>

	{#if activeCell}
		<div
			class="matrix-readout rounded-[6px] border border-slate bg-ink px-3 py-2 text-xs text-mist"
			role="status"
			aria-live="polite"
		>
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<span class="text-s text-gold-light">
					<strong>{activeCell.label}</strong>
					{#if heroHandClass && activeCell.label === heroHandClass}
						<span
							class="ml-1 rounded-[3px] border border-gold bg-amber-deep px-1.5 py-0.5 text-xs text-gold-light"
						>
							Your hand
						</span>
					{/if}
				</span>
				<span class="text-paper-shade">
					{activeCell.combo_count}
					{activeCell.combo_count === 1 ? 'combo' : 'combos'} · reach {formatProb(activeCell.reach)}
				</span>
			</div>
			{#if activeCell.reach <= 0.001 || activeCell.combo_count <= 0}
				<p class="mt-1 text-haze">Not in the assumed range at this node.</p>
			{:else}
				<div class="mt-1.5 flex flex-wrap gap-x-3 gap-y-1 text-paper">
					{#if activeCell.ev_bb !== null}
						<span>
							EV <strong class="text-gold-light">{formatSignedBb(activeCell.ev_bb)}</strong>
							{#if activeCell.ev_chips !== null}
								<span class="text-paper-shade">({formatSignedChips(activeCell.ev_chips)})</span>
							{/if}
						</span>
					{/if}
					{#if activeCell.equity !== null}
						<span>
							Equity <strong class="text-blue-light">{Math.round(activeCell.equity * 100)}%</strong>
						</span>
					{/if}
				</div>
				{#if activeBreakdown.length}
					<div class="mt-1.5 flex flex-wrap gap-1.5">
						{#each activeBreakdown as entry (entry.action.index)}
							<span
								class="rounded-[4px] border border-slate bg-deep-slate px-2 py-0.5 text-xs text-paper"
							>
								{entry.action.text || entry.action.label}:
								<strong class="text-gold-light">{formatProb(entry.freq)}</strong>
							</span>
						{/each}
					</div>
				{/if}
			{/if}
		</div>
	{/if}

	<ul
		class="flex flex-wrap gap-x-3 gap-y-1 text-xs text-paper-shade"
		aria-label="Matrix action legend"
	>
		{#each MATRIX_LEGEND_ITEMS as item (item.category)}
			<li class="inline-flex items-center gap-1.5">
				<span
					class={['inline-block size-5 rounded-[3px] border', matrixCellTone(item.category)]}
					aria-hidden="true"
				></span>
				<span>{item.label}</span>
			</li>
		{/each}
	</ul>
</div>
