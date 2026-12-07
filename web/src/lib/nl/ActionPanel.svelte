<script lang="ts">
	import type { ActionKind, HandInfo, Legal } from '../protocol-v2.ts';
	import {
		callLabel,
		clampAmount,
		formatAmount,
		raiseLabel,
		stepAmount,
		streetPresets
	} from './bet.ts';
	import { ownKey, tableKey } from './shortcuts.ts';

	let {
		legal,
		hand,
		turnSeq,
		disabled,
		keys = false,
		bigBlind = 0,
		displayInBb = false,
		preflopPresets,
		postflopPresets,
		onact
	}: {
		legal: Legal;
		hand: HandInfo;
		/** Identifies the turn, so the amount resets for each new one. */
		turnSeq: number;
		disabled: boolean;
		/** The table's keys (P6.5): F, C, R and 1 to 6 for the sizes. */
		keys?: boolean;
		/** Table big blind in chips, for BB display, preflop presets and ±1 BB stepping (P13.1). */
		bigBlind?: number;
		/** Show amounts in big blinds instead of raw chips (P13.1). */
		displayInBb?: boolean;
		/** Custom preflop open-raise preset BB multiples (P13.1). */
		preflopPresets?: readonly number[];
		/** Custom postflop pot-percentage presets (P13.1). */
		postflopPresets?: readonly number[];
		onact: (action: ActionKind, amount?: number) => void;
	} = $props();

	let amount = $state(0);
	/** The size last picked by its button, for as long as the amount is still that size. */
	let picked = $state<string | null>(null);
	let lastTurn = -1;
	$effect.pre(() => {
		if (turnSeq !== lastTurn) {
			lastTurn = turnSeq;
			amount = legal.min_to;
			picked = null;
		}
	});

	const bbStep = $derived(bigBlind > 0 ? bigBlind : 1);
	const format = (n: number) => formatAmount(n, bigBlind, displayInBb);
	const sizes = $derived(
		streetPresets(legal, hand, {
			bigBlind,
			preflopBb: preflopPresets,
			postflopPct: postflopPresets
		})
	);
	const target = $derived(clampAmount(amount, legal));
	const canRaise = $derived(legal.raise_kind !== null && legal.max_to >= legal.min_to);
	const bbInputValue = $derived(bigBlind > 0 ? Number((target / bigBlind).toFixed(2)) : target);
	// One size is lit at a time. Two can come to the same amount when custom values clamp:
	// the one picked is lit then, or else the first of them.
	const lit = $derived(
		(
			sizes.find((size) => size.label === picked && size.amount === target) ??
			sizes.find((size) => size.amount === target)
		)?.label ?? null
	);

	function stepBy(delta: number) {
		if (disabled || !canRaise || legal.max_to <= legal.min_to) return;
		amount = stepAmount(target, delta, legal);
		picked = null;
	}

	function onSliderWheel(event: WheelEvent) {
		if (disabled || !canRaise || legal.max_to <= legal.min_to) return;
		event.preventDefault();
		stepBy(event.deltaY < 0 ? bbStep : -bbStep);
	}

	// The keys act as the buttons would, and only when one of them could be pressed.
	function keydown(event: KeyboardEvent) {
		if (!keys || disabled || event.repeat || ownKey(event)) return;
		if (event.key === '6') {
			const size = sizes[5];
			if (!size || !(canRaise && legal.max_to > legal.min_to)) return;
			amount = size.amount;
			picked = size.label;
			event.preventDefault();
			return;
		}
		const key = tableKey(event.key);
		if (key === null) return;
		if (key === 'fold') {
			if (!legal.can_fold) return;
			onact('fold');
		} else if (key === 'call') {
			onact(legal.can_check ? 'check' : 'call');
		} else if (key === 'raise') {
			if (!canRaise) return;
			onact(legal.raise_kind ?? 'bet', target);
		} else {
			const size = sizes[key.size];
			if (!size || !(canRaise && legal.max_to > legal.min_to)) return;
			amount = size.amount;
			picked = size.label;
		}
		event.preventDefault();
	}

	// The three main buttons: tall, with room for a label on two lines.
	const main =
		'min-h-30 px-2 text-center leading-[1.1] whitespace-normal lt-640:min-h-28 lt-640:text-s';
</script>

<svelte:window onkeydown={keydown} />

<!-- The table gives the panel the keyboard when the turn comes (P6.6), and Tab goes on from it. -->
<div
	class="panel ui-panel grid animate-slide gap-4 p-2 outline-none"
	role="group"
	aria-label="Your action"
	tabindex="-1"
>
	{#if canRaise && legal.max_to > legal.min_to}
		<div class="sizing grid gap-2">
			<div class="presets grid auto-cols-[minmax(0,1fr)] grid-flow-col gap-2 lt-640:gap-1">
				{#each sizes as preset (preset.label)}
					<button
						type="button"
						class="ui-btn small choice min-w-0 truncate px-1 lt-640:text-xs side:text-xs"
						aria-pressed={preset.label === lit}
						aria-label={`${preset.label}: ${format(preset.amount)}`}
						{disabled}
						onclick={() => {
							amount = preset.amount;
							picked = preset.label;
						}}
					>
						{preset.shortLabel}
					</button>
				{/each}
			</div>
			<div
				class="slider grid grid-cols-[auto_minmax(0,1fr)_auto_96px] items-center gap-2 lt-640:grid-cols-[auto_minmax(0,1fr)_auto_82px] side:grid-cols-[auto_minmax(0,1fr)_auto_68px]"
				onwheel={onSliderWheel}
			>
				<button
					type="button"
					class="ui-btn small stepper px-2"
					aria-label="Decrease by 1 big blind"
					title="Decrease by 1 big blind"
					disabled={disabled || target <= legal.min_to}
					onclick={() => stepBy(-bbStep)}
				>
					−
				</button>
				<input
					class="ui-range min-w-0"
					type="range"
					min={legal.min_to}
					max={legal.max_to}
					step="1"
					bind:value={amount}
					oninput={() => (picked = null)}
					aria-label={legal.raise_kind === 'bet' ? 'Bet amount' : 'Raise to'}
					aria-valuetext={format(target)}
					{disabled}
				/>
				<button
					type="button"
					class="ui-btn small stepper px-2"
					aria-label="Increase by 1 big blind"
					title="Increase by 1 big blind"
					disabled={disabled || target >= legal.max_to}
					onclick={() => stepBy(bbStep)}
				>
					+
				</button>
				{#if displayInBb && bigBlind > 0}
					<input
						class="ui-field amount w-full text-right"
						type="number"
						inputmode="decimal"
						min={Number((legal.min_to / bigBlind).toFixed(2))}
						max={Number((legal.max_to / bigBlind).toFixed(2))}
						step="0.5"
						value={bbInputValue}
						oninput={(e) => {
							const parsed = Number(e.currentTarget.value);
							if (Number.isFinite(parsed)) {
								amount = Math.round(parsed * bigBlind);
								picked = null;
							}
						}}
						onblur={() => (amount = target)}
						aria-label={legal.raise_kind === 'bet'
							? 'Bet amount in big blinds'
							: 'Raise to, in big blinds'}
						{disabled}
					/>
				{:else}
					<input
						class="ui-field amount w-full text-right"
						type="number"
						inputmode="numeric"
						min={legal.min_to}
						max={legal.max_to}
						step="1"
						bind:value={amount}
						onblur={() => (amount = target)}
						aria-label={legal.raise_kind === 'bet' ? 'Bet amount in chips' : 'Raise to, in chips'}
						{disabled}
					/>
				{/if}
			</div>
		</div>
	{/if}
	<div class="main grid auto-cols-[1fr] grid-flow-col gap-4">
		{#if legal.can_fold}
			<button type="button" class="ui-btn red {main}" {disabled} onclick={() => onact('fold')}>
				Fold
			</button>
		{/if}
		<button
			type="button"
			class="ui-btn blue {main}"
			{disabled}
			onclick={() => onact(legal.can_check ? 'check' : 'call')}
		>
			{callLabel(legal, format)}
		</button>
		{#if canRaise}
			<button
				type="button"
				class="ui-btn amber {main}"
				{disabled}
				onclick={() => onact(legal.raise_kind ?? 'bet', target)}
			>
				{raiseLabel(legal, target, format)}
			</button>
		{/if}
	</div>
</div>
