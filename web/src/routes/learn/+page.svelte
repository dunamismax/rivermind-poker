<script lang="ts">
	// How to play (P6.7): a beginner's guide to no-limit hold'em as RiverMind deals it,
	// with a hand played through. The worked hand is in learn.ts, where learn.spec.ts
	// plays it through the engine.
	import { resolve } from '$app/paths';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PlayingCard from '#lib/components/PlayingCard.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { parseCards, WORKED_HAND } from '#lib/nl/learn.ts';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	const list = 'list-disc pl-10 [&>li+li]:mt-3';
	const terms = 'my-6 [&>dd]:mt-1 [&>dd]:ml-10 [&>dt]:mt-5 [&>dt]:text-paper';
	const row = 'flex flex-wrap gap-2 [--k:0.75] lt-460:[--k:0.6]';

	const [small, big] = WORKED_HAND.blinds;
	const hole = $derived(parseCards(WORKED_HAND.hole));
	const steps = $derived(
		WORKED_HAND.steps.map((step) => ({
			...step,
			cards: step.board ? parseCards(step.board) : []
		}))
	);
	const opponent = $derived(parseCards(WORKED_HAND.opponent));
	const chips = (n: number) => n.toLocaleString('en-US');
	/** What you put in: the raise to 300, the flop's bet of 400 and the river's call of 900. */
	const PUT_IN = 300 + 400 + 900;
	const pot = WORKED_HAND.steps[WORKED_HAND.steps.length - 1].pot;
</script>

<PageMeta path="/learn" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">How to play no-limit hold’em</h2>
		<p class="lead text-paper">
			Texas hold’em is the poker most people play. Each player gets two cards of their own, five
			more are shared by everyone, and the best five-card hand wins the chips in the middle, unless
			everyone else folds first. This guide takes you from your first hand to the showdown. Chips
			here are play chips only: they cost nothing and are worth nothing.
		</p>
		<p class="mt-6">
			<a class="ui-btn amber" href={resolve('/')}>Practice against bots</a>
			<span class="ml-4 text-s text-haze lt-460:mt-3 lt-460:ml-0 lt-460:block">
				No sign-up: the lobby’s “Practice vs bots” deals you in at once.
			</span>
		</p>

		<section aria-labelledby="button">
			<h3 id="button" class={heading}>The button and the blinds</h3>
			<p>
				One seat holds the <strong class="text-paper">button</strong>, which marks the dealer for
				the hand and moves one seat to the left after every hand. Before the cards come, the two
				players to its left put in forced bets, the <strong class="text-paper">blinds</strong>, so
				there is always something to play for: the <strong class="text-paper">small blind</strong>
				and then the <strong class="text-paper">big blind</strong>, twice as much. At blinds of {small}
				and {big}, the small blind puts in {small} and the big blind {big}.
			</p>
			<p class="mt-4">
				With only two players, <em>heads-up</em>, the button posts the small blind itself and the
				other player the big blind.
			</p>
		</section>

		<section aria-labelledby="rounds">
			<h3 id="rounds" class={heading}>Four rounds of betting</h3>
			<dl class={terms}>
				<dt>Before the flop</dt>
				<dd>
					Everyone gets two cards face down, their <em>hole cards</em>. The player left of the big
					blind acts first, and the big blind last.
				</dd>
				<dt>The flop</dt>
				<dd>
					Three cards are dealt face up in the middle, the <em>board</em>, shared by everyone.
				</dd>
				<dt>The turn</dt>
				<dd>A fourth card on the board.</dd>
				<dt>The river</dt>
				<dd>The fifth and last card.</dd>
			</dl>
			<p>
				After each deal there is a round of betting, going round the table to the left. From the
				flop on, the first player still in to the left of the button acts first, so the button acts
				last, which is why it is the best seat. Heads-up, the button acts first before the flop and
				last after it.
			</p>
		</section>

		<section aria-labelledby="actions">
			<h3 id="actions" class={heading}>Your turn</h3>
			<p>When it is your turn, the buttons at the foot of the table offer what you can do:</p>
			<dl class={terms}>
				<dt>Check</dt>
				<dd>Pass without putting chips in, when nobody has bet on this round.</dd>
				<dt>Bet</dt>
				<dd>Put chips in when nobody has: at least one big blind.</dd>
				<dt>Call</dt>
				<dd>Match the bet in front of you.</dd>
				<dt>Raise</dt>
				<dd>
					Make the bet bigger. A raise must go up by at least the last bet or raise: facing a bet of
					400, the smallest raise is to 800.
				</dd>
				<dt>Fold</dt>
				<dd>
					Give up the hand and whatever you have put in. Fold is offered only when there is a bet to
					call: when you can check for free, there is nothing to fold to.
				</dd>
			</dl>
			<p>
				<strong class="text-paper">No-limit</strong> means a bet or raise can be any amount from the
				smallest allowed up to every chip you have: going <em>all-in</em>. A player all-in for less
				than a bet can still win what they matched; the rest goes into a side pot for the others.
				Each turn has a clock, and when it runs out you check if you can, and fold if you cannot.
			</p>
		</section>

		<section aria-labelledby="showdown">
			<h3 id="showdown" class={heading}>The showdown</h3>
			<p>
				If everyone but one player folds, that player wins the pot at once, and shows nothing. If
				two or more are still in after the river’s betting, they show their hands. Each makes the
				best five-card hand from their two cards and the five on the board, using both, one or none
				of their own. <a class="text-gold-light" href={resolve('/hand-rankings')}>
					The hand rankings
				</a> say which hand beats which.
			</p>
			<p class="mt-4">
				The player who made the last bet or raise on the river shows first; if the river was checked
				round, the first player left of the button does. After that, a hand is shown only if it
				beats or ties the best one shown so far. A hand that cannot win is <em>mucked</em>, put away
				unseen, without you having to do anything.
				<a class="text-gold-light" href={resolve('/rules')}> The table rules </a> have the details, side
				pots included.
			</p>
		</section>

		<section aria-labelledby="example">
			<h3 id="example" class={heading}>A hand, played through</h3>
			<p>
				Three players, each with {chips(WORKED_HAND.stack)} chips, at blinds of {small} and {big}.
				You are on the button and look down at the ace of spades and the queen of diamonds.
			</p>
			<div class="{row} mt-5" role="group" aria-label="Your cards">
				{#each hole as card, i (i)}<PlayingCard {card} />{/each}
			</div>
			<ol class="mt-6 grid gap-7">
				{#each steps as step (step.street)}
					<li>
						<h4 class="mb-2 text-paper">{step.street}</h4>
						{#if step.cards.length}
							<div class="{row} mb-3" role="group" aria-label="The board">
								{#each step.cards as card, i (i)}<PlayingCard {card} />{/each}
							</div>
						{/if}
						{#if step.street === 'Showdown'}
							<div class="{row} mb-3" role="group" aria-label="The big blind’s cards">
								{#each opponent as card, i (i)}<PlayingCard {card} />{/each}
							</div>
						{/if}
						<p>{step.text}</p>
						<p class="mt-1 text-s text-haze">Pot: {chips(step.pot)}</p>
					</li>
				{/each}
			</ol>
			<p class="mt-6">
				You put in {chips(PUT_IN)} and took back {chips(pot)}, a win of {chips(pot - PUT_IN)}. Every
				hand you play is kept under
				<a class="text-gold-light" href={resolve('/hands')}>Your hands</a>, where you can step
				through it again.
			</p>
		</section>

		<section aria-labelledby="next">
			<h3 id="next" class={heading}>Where to start</h3>
			<ul class={list}>
				<li>
					Press “Practice vs bots” in the lobby to play at once against bots, with practice chips
					that never touch your own.
				</li>
				<li>
					Play fewer hands than you want to, and more of them from the button. Strong starting cards
					are pairs and two high cards, such as ace and king.
				</li>
				<li>
					Every bot is labelled as a bot. <a class="text-gold-light" href={resolve('/bots')}>
						The bots
					</a> says how each plays, and how well.
				</li>
			</ul>
		</section>

		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
