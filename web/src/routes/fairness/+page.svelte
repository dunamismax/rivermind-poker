<script lang="ts">
	// Rules and fairness (P4.6): how the cards are dealt and kept private, and
	// the table rules where card rooms differ. docs/rules.md is the full text.
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import { QUOTED } from '#lib/fairness.ts';
	import { BOT_RULES, CONDUCT, TABLE_RULES } from '#lib/nl/content.ts';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	// Checks a downloaded proof with jq and shasum alone (P7.9, src/lib/deal.ts).
	const VERIFY_ROOT = `jq -j '.leaves | join(":")' proof.json | shasum -a 256`;
	const VERIFY_CARDS = [
		`jq -r '.opened[] | "\\(.place) \\(.card) rivermind-deal-v1:\\(.place):\\(.card):\\(.salt)"' proof.json |`,
		'while read -r place card text; do',
		'  leaf=$(jq -r ".leaves[$place]" proof.json)',
		'  hash=$(printf %s "$text" | shasum -a 256 | cut -c1-64)',
		'  [ "$hash" = "$leaf" ] && echo "$card matches" || echo "$card DOES NOT MATCH"',
		'done'
	].join('\n');
	const list = 'list-disc pl-10 [&>li+li]:mt-3';
</script>

<PageMeta path="/fairness" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Rules and fair dealing</h2>
		<p class="lead text-paper">
			RiverMind Poker deals no-limit Texas hold’em for play chips only: chips can never be bought,
			sold or cashed out, and have no value. This page explains how every hand is dealt and how the
			tables run.
		</p>

		<section aria-labelledby="dealing">
			<h3 id="dealing" class={heading}>How the cards are dealt</h3>
			<ul class={list}>
				<li>
					Every hand uses a full 52-card deck, shuffled from scratch on the server before the hand.
					The shuffle draws on the operating system’s cryptographic random number generator (Node’s
					<code class="text-green-light">crypto.randomInt</code>), the same source used for
					passwords and keys, so no one can predict or influence the order of the cards.
				</li>
				<li>
					Cards come off the top of the deck in order, as a dealer deals them: two hole cards to
					each player, starting left of the button, and a burn card before the flop, the turn and
					the river.
				</li>
				<li>
					The server deals and keeps the deck. Your browser is sent your own cards and the board,
					never anyone else’s hole cards or the cards still in the deck. Cards are revealed only
					when a hand is shown at showdown.
				</li>
				<li>
					Hands that are folded or mucked stay hidden from everyone, including in hand histories.
				</li>
			</ul>
		</section>

		<section aria-labelledby="odds">
			<h3 id="odds" class={heading}>How often rare hands come up</h3>
			<p>
				Big hands feel more common than they are, because at a full table someone is always dealt
				something. These are the exact odds, counted over every possible deal rather than estimated,
				and the live dealer is tested against them over millions of hands, as is every hand the site
				has stored.
			</p>
			<ul class={list}>
				<li>
					You are dealt a given pocket pair, such as aces, once in {QUOTED.givenPair} hands, and some
					pocket pair once in {QUOTED.anyPair}. At a nine-seat table, someone holds pocket aces
					about once in {QUOTED.acesAtNine} hands, and at six seats once in {QUOTED.acesAtSix}.
				</li>
				<li>
					Your seven cards make four of a kind once in {QUOTED.quadsForYou} hands and a straight flush
					once in {QUOTED.straightFlushForYou}, if you play every hand to the river.
				</li>
				<li>
					If every hand at a nine-seat table were played to the river, someone would hold four of a
					kind about once in {QUOTED.quadsAtNine} hands, and four aces once in {QUOTED.quadAcesAtNine}.
					Heads-up it is once in {QUOTED.quadsAtTwo}.
				</li>
			</ul>
		</section>

		<section aria-labelledby="verify">
			<h3 id="verify" class={heading}>Check a deal yourself</h3>
			<p>
				Every hand is sealed before it is played. When the cards are shuffled, the server gives each
				of the deck’s 52 places a secret random salt and computes, for each place, a SHA-256 hash of
				the place, its card and its salt. The hash of those 52 hashes together is the hand’s
				<em>commitment</em>, which the table shows while the hand is played. Changing any card after
				that would change the commitment.
			</p>
			<p class="mt-3">
				After the hand, its page in <a class="text-gold-light" href={resolve('/hands')}>
					your hand history
				</a>
				gives the 52 hashes and opens only the places you were allowed to see: your own cards, the board
				and any hand shown at showdown, each with its salt. Nobody else’s folded cards are opened, and
				an unopened hash reveals nothing. <strong class="text-paper">Check the deal</strong> there
				checks it in your browser, and says whether your browser saw the same commitment when the
				hand was dealt. To check without this site, download the proof and run, with
				<code class="text-green-light">jq</code> and <code class="text-green-light">shasum</code>:
			</p>
			<!-- It may scroll, so the keyboard can reach it (as on Your hands). -->
			<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
			<pre
				role="region"
				aria-label="Command that prints the commitment"
				tabindex="0"
				class="ui-inset my-4 overflow-auto p-4 text-s whitespace-pre text-paper">{VERIFY_ROOT}</pre>
			<p>prints the commitment, and</p>
			<!-- It may scroll, so the keyboard can reach it (as on Your hands). -->
			<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
			<pre
				role="region"
				aria-label="Command that checks each card"
				tabindex="0"
				class="ui-inset my-4 overflow-auto p-4 text-s whitespace-pre text-paper">{VERIFY_CARDS}</pre>
			<p>
				checks each card you saw against its sealed place. The commitment shows that the deck was
				fixed when the hand was dealt and never changed while it was played; that the shuffle itself
				is fair is what the tests above show.
			</p>
		</section>

		<section aria-labelledby="bots">
			<h3 id="bots" class={heading}>Bots play by the same rules</h3>
			<ul class={list}>
				{#each BOT_RULES as rule (rule)}<li>{rule}</li>{/each}
			</ul>
		</section>

		<section aria-labelledby="history">
			<h3 id="history" class={heading}>Check any hand you played</h3>
			<p>
				Every finished hand is stored. <a class="text-gold-light" href={resolve('/hands')}>
					Your hands
				</a> lists the hands you were dealt into, with your cards, the board, every action and every hand
				shown at showdown, so you can check how each one played out.
			</p>
		</section>

		<section aria-labelledby="table-rules">
			<h3 id="table-rules" class={heading}>Table rules</h3>
			<dl class="my-10 [&>dd]:mt-1 [&>dd]:ml-10 [&>dt]:mt-5 [&>dt]:text-paper">
				{#each TABLE_RULES as rule (rule.term)}<dt>{rule.term}</dt>
					<dd>{rule.text}</dd>{/each}
			</dl>
		</section>

		<section aria-labelledby="voice-code">
			<h3 id="voice-code" class={heading}>Check the code that encrypts voice</h3>
			<p>
				Table voice is encrypted in your browser, by code this site sends it, so the encryption is
				only as trustworthy as that code. The source is public, and each release publishes
				<a class="text-gold-light" href="/voice-files.json" rel="external">
					the hash of every file
				</a> its pages run, voice’s own first. Anyone can build the same version from the source and compare.
			</p>
		</section>

		<section aria-labelledby="conduct">
			<h3 id="conduct" class={heading}>Playing fair</h3>
			<p>{CONDUCT}</p>
		</section>
		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
