<script lang="ts">
	// The public rules (P6.7): docs/rules.md as a player needs it, above all when Fold is
	// offered, who shows first at showdown and when a hand is mucked by itself. Each
	// example here is one of docs/rules.md's.
	import { resolve } from '$app/paths';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { REPOSITORY } from '#lib/nl/content.ts';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	const list = 'list-disc pl-10 [&>li+li]:mt-3';
	const example = 'mt-4 ui-inset px-6 py-4 text-s';
</script>

<PageMeta path="/rules" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Table rules</h2>
		<p class="lead text-paper">
			Every RiverMind table plays no-limit Texas hold’em with one 52-card deck, at 2 to 9 seats, for
			play chips only. The server deals and runs every hand by these rules, for people and bots
			alike. New to the game? Start with <a class="text-gold-light" href={resolve('/learn')}>
				how to play
			</a>.
		</p>

		<section aria-labelledby="order">
			<h3 id="order" class={heading}>The button, the blinds and the order of play</h3>
			<ul class={list}>
				<li>
					The two players left of the button post the small and big blinds. Heads-up, the button
					posts the small blind. The button moves to the next player dealt in after every hand.
				</li>
				<li>
					Before the flop, the player left of the big blind acts first; heads-up, the button does.
					On the flop, turn and river, the first player still in left of the button acts first.
				</li>
				<li>
					A player who sits down is dealt in from the next hand, with no blinds to make up. A player
					who leaves during a hand folds it.
				</li>
			</ul>
		</section>

		<section aria-labelledby="turn">
			<h3 id="turn" class={heading}>What you can do on your turn</h3>
			<ul class={list}>
				<li>
					<strong class="text-paper">Check</strong> when you have matched the bet, or nobody has
					bet. <strong class="text-paper">Call</strong> to match a bet. You can always call all-in for
					less than the bet.
				</li>
				<li>
					<strong class="text-paper">Fold</strong> is offered only when there is something to call. When
					you can check, you are not offered Fold: checking costs nothing and keeps you in.
				</li>
				<li>
					<strong class="text-paper">Bet</strong> at least one big blind, and
					<strong class="text-paper">raise</strong> by at least the largest bet or raise made on this
					round, and never by less than a big blind. Before the flop the big blind counts as the first
					bet, so the first raise is to at least two big blinds. Any bet can go up to all your chips.
				</li>
				<li>
					An all-in for less than a full raise does not reopen the betting: a player who has already
					acted can then only call or fold. When everyone else still in is all-in, nobody can raise.
				</li>
				<li>
					Each turn has a clock, 20 seconds unless the table sets another, and then your time bank.
					When both run out you check if you can, and fold if you cannot.
				</li>
			</ul>
		</section>

		<section aria-labelledby="pots">
			<h3 id="pots" class={heading}>Pots</h3>
			<ul class={list}>
				<li>
					A bet nobody calls goes back to the player who made it. If everyone else folds, the last
					player in wins the pot at once and shows nothing.
				</li>
				<li>
					When players are all-in for different amounts, the pot is split into a main pot and side
					pots. A player can win only the pots they put chips into, each pot goes to the best hand
					among the players in it, and equal hands share it.
				</li>
			</ul>
		</section>

		<section aria-labelledby="showdown">
			<h3 id="showdown" class={heading}>Who shows first, and which hands are mucked</h3>
			<ul class={list}>
				<li>
					If there was a bet or raise on the river, the last player to bet or raise shows first,
					whatever they hold. If the river was checked round, the first player still in left of the
					button shows first. The others follow in turn, going left.
				</li>
				<li>
					The first hand is always shown. After it, a hand is shown only if it beats or ties the
					best hand shown so far for a pot it can win, or if nobody has shown for that pot yet. Any
					other hand is mucked automatically, unseen by anyone, so you never show a hand that cannot
					win. Every winner is shown.
				</li>
				<li>
					When the betting is over because players are all-in, every hand still in is turned face up
					at once, before the rest of the board is dealt.
				</li>
				<li>
					Before the next hand starts, you may choose <strong>Show cards</strong> to reveal a mucked
					losing hand or an uncontested pot win (or <strong>Muck</strong> to keep it hidden). A folded
					hand is never shown, winning and all-in hands are always shown, and a mucked hand stays in your
					own hand history alone.
				</li>
			</ul>
			<p class={example}>
				<strong class="text-paper">A called river bettor shows a losing hand first.</strong> The button
				is on seat 0. On the river seat 1 bets and seats 3 and 5 call. Seat 1 made the last bet, so seat
				1 shows first, with two pair. Seat 3 holds one pair, which loses to two pair, so seat 3’s hand
				is mucked unseen. Seat 5 holds a straight, which beats two pair, so seat 5 shows and wins. Had
				the river been checked round, seat 1 would still show first, as the first player left of the button.
			</p>
			<p class={example}>
				<strong class="text-paper">A side pot.</strong> The button is on seat 0. Player A in seat 1 went
				all-in on the turn, so A can win only the main pot. B in seat 2 and C in seat 3 kept betting,
				and the river was checked. A shows first, as the first player left of the button, with a flush.
				B holds three of a kind, which cannot win the main pot, but nobody has shown for the side pot,
				so B shows. C holds one pair, which loses both pots, so C’s hand is mucked.
			</p>
		</section>

		<section aria-labelledby="full">
			<h3 id="full" class={heading}>The full rules</h3>
			<p>
				The rules in full, with worked examples for side pots, odd chips, short blinds and timeouts,
				are in <a class="text-gold-light" href="{REPOSITORY}/docs/rules.md" rel="external">
					the project’s rules document
				</a>. How the cards are shuffled and kept private is on
				<a class="text-gold-light" href={resolve('/fairness')}>Rules and fair dealing</a>.
			</p>
		</section>

		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
