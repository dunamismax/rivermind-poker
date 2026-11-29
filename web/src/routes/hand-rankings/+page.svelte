<script lang="ts">
	// The hand rankings (P6.7), best first, each with an example that learn.spec.ts holds
	// to the evaluator.
	import { resolve } from '$app/paths';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PlayingCard from '#lib/components/PlayingCard.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { KICKER_EXAMPLE, parseCards, RANKINGS } from '#lib/nl/learn.ts';
	import { nameHand } from '#lib/nl/hand-name.ts';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	const row = 'flex flex-wrap gap-2 [--k:0.75] lt-460:[--k:0.6]';

	const hands = $derived(
		RANKINGS.map((ranking) => {
			const cards = parseCards(ranking.example);
			return { ...ranking, cards, name: nameHand(cards).name };
		})
	);
	const board = $derived(parseCards(KICKER_EXAMPLE.board));
	const first = $derived(parseCards(KICKER_EXAMPLE.first));
	const second = $derived(parseCards(KICKER_EXAMPLE.second));
</script>

<PageMeta path="/hand-rankings" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Poker hand rankings</h2>
		<p class="lead text-paper">
			At the showdown each player makes the best five-card hand from their two cards and the five on
			the board. These are the hands, from the best down. A hand higher on the list beats any hand
			below it, and suits never rank: spades are worth no more than clubs.
		</p>

		<ol class="mt-8 grid gap-9">
			{#each hands as hand, n (hand.class)}
				<li class="grid gap-3">
					<h3 class="text-m text-gold-light">{n + 1}. {hand.title}</h3>
					<div class={row} role="group" aria-label="{hand.title}: {hand.name}">
						{#each hand.cards as card, i (i)}<PlayingCard {card} />{/each}
					</div>
					<p>{hand.text}</p>
				</li>
			{/each}
		</ol>

		<section aria-labelledby="ties">
			<h3 id="ties" class={heading}>Ties and kickers</h3>
			<p>
				When two hands are of the same kind, the cards that make it decide first, then the rest of
				the five, the <em>kickers</em>, highest first. Cards outside the best five never play. If
				every one of the five cards ties, the pot is split; an odd chip goes to the first winner
				left of the button.
			</p>
			<p class="mt-4">For example, the board is:</p>
			<div class="{row} mt-3" role="group" aria-label="The board">
				{#each board as card, i (i)}<PlayingCard {card} />{/each}
			</div>
			<div
				class="mt-5 grid grid-cols-[repeat(2,auto)] justify-start gap-x-10 gap-y-3 lt-460:grid-cols-[auto]"
			>
				<div class="grid gap-2">
					<span class="text-paper">One player holds</span>
					<div class={row} role="group" aria-label="The first player’s cards">
						{#each first as card, i (i)}<PlayingCard {card} />{/each}
					</div>
				</div>
				<div class="grid gap-2">
					<span class="text-paper">The other holds</span>
					<div class={row} role="group" aria-label="The second player’s cards">
						{#each second as card, i (i)}<PlayingCard {card} />{/each}
					</div>
				</div>
			</div>
			<p class="mt-5">
				Both play two pair, kings and sevens, from the board. The fifth card decides: the first
				player’s ace beats the second’s queen, so the first player wins. Had the second player held
				the ace and four of clubs instead, both would play kings, sevens and an ace, and split the
				pot.
			</p>
		</section>

		<p class="mt-10">
			New to the game? <a class="text-gold-light" href={resolve('/learn')}>How to play</a> starts at the
			beginning.
		</p>

		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
