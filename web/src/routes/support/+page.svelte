<script lang="ts">
	// Support (P5D.15, brought forward from P6.7): answers to what players ask, how to
	// report a player, and how to reach the person who runs the site (Q-19). The App
	// Store listing's support URL.
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import { WALLET_HINT } from '#lib/nl/lobby.ts';
	import { CONTACT, REPORT_REVIEW_DAYS } from '#lib/nl/policies.ts';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
</script>

<PageMeta path="/support" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Support</h2>
		<p class="lead text-paper">
			Answers to what players ask most, how to report a player, and how to reach the person who runs
			RiverMind Poker.
		</p>

		<section aria-labelledby="questions">
			<h3 id="questions" class={heading}>Common questions</h3>
			<dl class="[&>dd]:mt-1 [&>dd]:ml-10 [&>dt]:mt-5 [&>dt]:text-paper">
				<dt>I’m out of chips.</dt>
				<dd>
					{WALLET_HINT} The lobby also offers a free daily bonus, and a reload to 20,000 when you run
					out (three times a day). Practice tables in the lobby play with chips of their own, at any balance.
				</dd>
				<dt>My chips and hands are gone.</dt>
				<dd>
					Your guest lives in this browser’s cookie, or in the app on your phone. Another browser, a
					private window, cleared cookies or the iPhone app each start a guest of their own, with
					its own chips. There is no way to move chips between guests. To play as one player
					everywhere, sign in with Google from your profile in each browser and in the app; your
					guest becomes your account the first time. An account made with Apple, in the app, signs
					in from the app.
				</dd>
				<dt>Voice says it cannot connect.</dt>
				<dd>
					Voice’s audio uses port 3478, over UDP or TCP, and some networks (offices, schools, public
					Wi-Fi) block it. The table plays on without voice. Try another network, such as your
					phone’s mobile data.
				</dd>
				<dt>Nobody can hear me.</dt>
				<dd>
					Check that you joined voice with the microphone rather than to listen only, that you are
					not muted, and that your browser or phone allows this site or the app to use the
					microphone. With push to talk on, hold the key or the button while you speak.
				</dd>
				<dt>Is this gambling?</dt>
				<dd>
					No. Chips have no value and can never be bought, sold or cashed out. See <a
						class="text-gold-light"
						href={resolve('/terms')}
					>
						the terms
					</a>.
				</dd>
				<dt>How do I delete my data?</dt>
				<dd>
					<a class="text-gold-light" href={resolve('/profile')}>Your profile</a> deletes your guest or
					account and everything it has, for good. In the app it is “Delete this guest” (or “Delete this
					account”), near the end of the lobby.
				</dd>
			</dl>
		</section>

		<section aria-labelledby="report">
			<h3 id="report" class={heading}>Report a player</h3>
			<p>
				At the table, select the player’s name and choose Report. Mute and Block are there too, and
				work at once. Every report is reviewed within {REPORT_REVIEW_DAYS} days;
				<a class="text-gold-light" href={resolve('/terms')}>the terms</a> say what can follow.
			</p>
		</section>

		<section aria-labelledby="contact">
			<h3 id="contact" class={heading}>Ask a question or report a problem</h3>
			<p>
				Open an issue on
				{#each CONTACT as place, i (place.url)}{i > 0 ? ' or ' : ''}<a
						class="text-gold-light"
						href={place.url}
						rel="external"
					>
						{place.name}
					</a>{/each}. Say what you saw, on which page or table, and in which browser or which
				version of the app. Issues are public, so leave out anything private.
			</p>
		</section>

		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
