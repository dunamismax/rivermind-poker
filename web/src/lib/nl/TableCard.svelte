<script lang="ts">
	// Theme-aware playing card (P13.2): keeps PlayingCard's exact 71 × 95 device-pixel-snapped
	// box while honouring two-colour vs four-colour faces, felt-matched empty slots, and
	// showdown winning-card highlights without shifting card geometry.
	import { cardBackPath, type CardBack } from '../card-assets.ts';
	import type { Card } from '../protocol-v2.ts';
	import { cardName } from '../wording.ts';
	import type { DeckColors, FeltPalette } from './preferences.ts';
	import { preferences } from './preferences.svelte.ts';
	import { cardFaceUrl, cardSlotUrl } from './theme-cards.ts';

	let {
		card,
		large = false,
		back,
		deck,
		felt,
		highlight = false,
		dimmed = false
	}: {
		card: Card | null | undefined;
		large?: boolean;
		back?: CardBack;
		deck?: DeckColors;
		felt?: FeltPalette;
		/** Subtly highlight as one of the winning 5 cards at showdown without shifting box size. */
		highlight?: boolean;
		/** Gently dim non-winning cards during a showdown highlight. */
		dimmed?: boolean;
	} = $props();

	const activeDeck = $derived(deck ?? preferences.deck);
	const activeFelt = $derived(felt ?? preferences.felt);
</script>

{#if card === undefined}
	<img
		class="card slot"
		class:large
		src={cardSlotUrl(activeFelt)}
		alt=""
		aria-hidden="true"
		draggable="false"
	/>
{:else if card === null}
	<img
		class="card back"
		class:large
		src={cardBackPath(back ?? preferences.back)}
		alt="Face-down card"
		draggable="false"
	/>
{:else}
	<img
		class="card face"
		class:large
		class:win={highlight}
		class:dimmed={dimmed && !highlight}
		src={cardFaceUrl(card, activeDeck)}
		alt={cardName(card)}
		data-deck={activeDeck}
		data-winning={highlight ? 'true' : undefined}
		draggable="false"
	/>
{/if}

<style>
	.card {
		--card-k: var(--k, 1);
		--card-s: max(
			min(var(--card-min, 1), round(down, var(--dpr, 1), 1)),
			round(nearest, calc(var(--card-k) * var(--dpr, 1)), 1)
		);
		--card-a: calc(1px * var(--card-s) / var(--dpr, 1));
		display: block;
		flex: none;
		max-width: none;
		width: calc(71 * var(--card-a));
		height: calc(95 * var(--card-a));
		user-select: none;
		-webkit-user-select: none;
		filter: drop-shadow(0 calc(1.5 * var(--card-a)) calc(2 * var(--card-a)) rgb(0 0 0 / 0.35));
		animation: deal calc(0.24s * var(--motion, 1)) cubic-bezier(0.2, 0.7, 0.2, 1);
	}
	.slot {
		filter: none;
		animation: none;
	}
	.large {
		--card-k: calc(var(--k, 1) + 0.5);
	}
	/* Showdown winning-card ring: box-shadow & opacity never shift card boxes (P13.2). */
	.win {
		border-radius: calc(6 * var(--card-a));
		box-shadow:
			0 0 0 2px var(--color-gold-light),
			0 0 12px rgb(240 189 79 / 0.55);
	}
	.dimmed {
		opacity: 0.62;
	}
	@keyframes deal {
		from {
			transform: translateY(calc(-12 * var(--card-a))) rotate(-4deg);
			opacity: 0;
		}
	}
</style>
