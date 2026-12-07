<script lang="ts">
	// Multi-table switcher strip (P13.4): shows up to 4 open tables with mini
	// hole cards, pot, and pulsing turn-urgency countdown, plus "+ Table" and
	// optional desktop 2-up / 2×2 tile layout toggles.
	import type { Card, TableView } from '../protocol-v2.ts';
	import { formatAmount, formatBlinds } from './bet.ts';
	import { MAX_OPEN_TABLES, type NlConnection } from './connection.svelte.ts';
	import { clockLeft } from './layout.ts';
	import { preferences } from './preferences.svelte.ts';
	import { myTurn as myTurnAt } from './table.ts';

	export type TileLayout = 'single' | 'split' | 'grid';

	let {
		connection,
		layout,
		now,
		onlayout
	}: {
		connection: NlConnection;
		layout: TileLayout;
		now: number;
		onlayout: (mode: TileLayout) => void;
	} = $props();

	const RANK: Record<number, string> = {
		10: 'T',
		11: 'J',
		12: 'Q',
		13: 'K',
		14: 'A'
	};
	const SUIT_GLYPH: Record<Card['suit'], string> = {
		clubs: '♣',
		diamonds: '♦',
		hearts: '♥',
		spades: '♠'
	};

	function cardLabel(card: Card): string {
		return `${RANK[card.rank] ?? String(card.rank)}${SUIT_GLYPH[card.suit]}`;
	}

	function cardTone(card: Card): string {
		if (card.suit === 'hearts') return 'text-red-light';
		if (card.suit === 'diamonds') {
			return preferences.deck === 'two' ? 'text-red-light' : 'text-blue-light';
		}
		if (card.suit === 'clubs') {
			return preferences.deck === 'two' ? 'text-paper' : 'text-green-light';
		}
		return 'text-paper';
	}

	function shortTitle(view: TableView | undefined, index: number): string {
		if (!view) return `Table ${index + 1}`;
		if (view.practice) return 'Practice';
		if (view.tournament) return view.name;
		return formatBlinds(
			view.settings.small_blind,
			view.settings.big_blind,
			view.settings.ante,
			preferences.displayInBb
		);
	}

	const count = $derived(connection.openTables.length);
</script>

<nav
	class="table-switcher ui-inset mb-3 flex min-w-0 flex-wrap items-center gap-2 px-3 py-2 text-s lt-640:mb-2 lt-640:px-2 lt-640:py-1"
	aria-label="Open tables"
>
	<div class="flex min-w-0 flex-1 flex-wrap items-center gap-2" role="tablist">
		{#each connection.openTables as tid, i (tid)}
			{@const v = connection.views[tid]}
			{@const active = !connection.browsingLobby && connection.tableId === tid}
			{@const myTurn = v ? myTurnAt(v) : false}
			{@const clock = myTurn && v?.turn ? clockLeft(v.turn, now) : null}
			{@const urgent = clock ? clock.bank || clock.seconds <= 5 : false}
			{@const seat = v && v.you.seat !== null ? v.seats[v.you.seat] : null}
			{@const cards = seat && !seat.folded && seat.cards?.length ? seat.cards : null}
			{@const pot = v?.hand && !v.hand.result ? v.hand.pot : null}
			<button
				type="button"
				role="tab"
				aria-selected={active}
				data-switch-table={tid}
				data-my-turn={myTurn ? 'true' : undefined}
				class={[
					'switch-tab ui-btn small flex min-w-0 items-center gap-2 px-3 py-1 text-left lt-640:px-2 lt-640:text-xs',
					active && 'blue',
					myTurn && !active && 'amber animate-nudge',
					myTurn && active && 'animate-nudge'
				]}
				onclick={() => connection.focusTable(tid)}
			>
				<span class="max-w-[116px] truncate font-[600] lt-640:max-w-[82px]">
					{shortTitle(v, i)}
				</span>
				{#if cards}
					<span
						class="mini-cards-pill inline-flex items-center gap-1 rounded-[4px] bg-ink px-1.5 py-0 font-mono text-xs"
						aria-label="Your cards"
					>
						{#each cards as card, ci (ci)}
							<span class={cardTone(card)}>{cardLabel(card)}</span>
						{/each}
					</span>
				{/if}
				{#if pot !== null && v}
					<span class="mini-pot text-xs text-gold-light lt-640:hidden">
						Pot {formatAmount(pot, v.settings.big_blind, preferences.displayInBb)}
					</span>
				{/if}
				{#if myTurn}
					<span
						class={[
							'turn-pill rounded-full px-2 py-0 text-xs whitespace-nowrap',
							urgent ? 'bg-red-dark text-white' : 'bg-gold text-ink'
						]}
					>
						{#if clock}{clock.bank ? 'Bank ' : ''}{clock.seconds}s{:else}Turn{/if}
					</span>
				{/if}
			</button>
		{/each}
	</div>

	<div class="flex shrink-0 items-center gap-2">
		{#if connection.browsingLobby}
			<button
				type="button"
				class="ui-btn small amber px-3"
				onclick={() => connection.cancelLobby()}
			>
				Back to table
			</button>
		{:else if count < MAX_OPEN_TABLES}
			<button
				type="button"
				class="ui-btn small px-3"
				data-add-table
				onclick={() => connection.openLobbyToAdd()}
			>
				+ Table
			</button>
		{/if}

		{#if count >= 2 && !connection.browsingLobby}
			<div
				class="inline-flex items-center gap-1 tall:hidden"
				role="group"
				aria-label="Table layout"
			>
				<button
					type="button"
					class="ui-btn small choice px-2"
					aria-pressed={layout === 'single'}
					data-layout="single"
					onclick={() => onlayout('single')}
				>
					1
				</button>
				<button
					type="button"
					class="ui-btn small choice px-2"
					aria-pressed={layout === 'split'}
					data-layout="split"
					onclick={() => onlayout('split')}
				>
					2-up
				</button>
				{#if count >= 3}
					<button
						type="button"
						class="ui-btn small choice px-2"
						aria-pressed={layout === 'grid'}
						data-layout="grid"
						onclick={() => onlayout('grid')}
					>
						2×2
					</button>
				{/if}
			</div>
		{/if}
	</div>
</nav>
