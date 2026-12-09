<script lang="ts">
	// The terms (P5D.15, brought forward from P6.7): play money only (D-1), voice for
	// adults (Q-10), how reports are handled and how fast (Q-19), and the site as it is.
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import { POLICIES_UPDATED, REPORT_REVIEW_DAYS, SOURCE } from '#lib/nl/policies.ts';

	// Written by scripts/third-party.js with every client build (P7.7).
	const NOTICES = '/third-party-notices.txt';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	const list = 'list-disc pl-10 [&>li+li]:mt-3';
</script>

<PageMeta path="/terms" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Terms</h2>
		<p class="lead text-paper">
			RiverMind Poker is a free game of no-limit Texas hold’em, on this site and in the iPhone app.
			By playing you agree to these terms. They are short, and they say what the site promises as
			well as what it asks of you.
		</p>
		<p class="mt-4 text-s text-haze">Last changed {POLICIES_UPDATED}.</p>

		<section aria-labelledby="chips">
			<h3 id="chips" class={heading}>Play chips only, forever</h3>
			<ul class={list}>
				<li>
					Chips have no value. They can never be bought, sold, cashed out, traded or given for
					anything of value, here or anywhere else, and nothing here is a prize of any value.
					Offering or asking to do any of that is against these terms.
				</li>
				<li>
					New guests are given chips, a guest who runs low is topped up once a day, and free reloads
					(a daily bonus, and a reload when you run out, a few times a day) add more. They are free
					play chips like the rest, counted apart from what you win or lose at the tables. The site
					never asks for money and has nothing to sell, in the browser or in the app.
				</li>
				<li>
					A Sit &amp; Go tournament’s buy-in and its prizes are play chips too, paid from and to
					your wallet like any other: a free one plays for places alone. A place a bot takes pays
					nothing, and a tournament cut short gives every entry back.
				</li>
				<li>
					Playing poker for play chips is no guide to playing it for money. If gambling troubles you
					or someone you know, help is available where you live.
				</li>
			</ul>
		</section>

		<section aria-labelledby="fair">
			<h3 id="fair" class={heading}>Play fair</h3>
			<ul class={list}>
				<li>
					Play your own hand. Don’t share cards or plans with others at the table, don’t sit several
					guests of your own at one table, and don’t let software choose your actions.
				</li>
				<li>
					Every bot is labelled as a bot. How each one plays, and how well, is on <a
						class="text-gold-light"
						href={resolve('/bots')}
					>
						the bots’ page
					</a>.
				</li>
				<li>
					Don’t try to break the site, slow it down or read what isn’t sent to you. If you find a
					way, please tell us (see <a class="text-gold-light" href={resolve('/support')}>
						Support
					</a>).
				</li>
			</ul>
		</section>

		<section aria-labelledby="accounts">
			<h3 id="accounts" class={heading}>Accounts and usernames</h3>
			<ul class={list}>
				<li>
					An account is optional: you can always play as a guest. Signing in with Google (or, in the
					iPhone app, with Apple) makes your guest your account. Keep one account; an account cannot
					be merged with another, and chips never move between players.
				</li>
				<li>
					A username is yours while your account lasts. It must not pretend to be the site, its
					staff, a bot or another person, and must not be rude or hateful. The person who runs the
					site can replace a username that breaks these terms with a random name.
				</li>
				<li>
					You can delete your account at any time from your profile; it goes with everything it has.
				</li>
			</ul>
		</section>

		<section aria-labelledby="voice">
			<h3 id="voice" class={heading}>Table voice is for adults</h3>
			<ul class={list}>
				<li>
					Voice is for people 18 or older. Only the people seated at a table speak and hear, and
					only those who chose to join.
				</li>
				<li>
					Be decent: no harassment, threats, hate or sexual talk, and nothing you would not say to a
					stranger at a real card table. Don’t record others without their consent.
				</li>
				<li>Voice is end-to-end encrypted, so the site cannot hear it, check it or keep it.</li>
			</ul>
		</section>

		<section aria-labelledby="reports">
			<h3 id="reports" class={heading}>Muting, blocking and reports</h3>
			<ul class={list}>
				<li>
					Select a player’s name at the table to mute them, block them or report them. A mute or a
					block works at once: you no longer see their reactions or hear them in voice. Two people
					who blocked each other cannot hear each other in voice, and quick seat keeps them at
					different tables.
				</li>
				<li>
					A report goes to the person who runs the site, who reviews every open report within {REPORT_REVIEW_DAYS}
					days, with the hands and tables it names. They can give a player a new name and suspend their
					speaking in voice, and they keep a note of what they decided.
				</li>
				<li>
					When three people at three tables report someone for what they said in voice within a day,
					that player’s speaking is suspended for a day at once, before anyone reviews it. They can
					still listen and play.
				</li>
			</ul>
		</section>

		<section aria-labelledby="site">
			<h3 id="site" class={heading}>The site as it is</h3>
			<ul class={list}>
				<li>
					The site is free and given as it is, without any promise that it will always be there or
					never go wrong. A table that closes gives every player back their chips, a hand under way
					included.
				</li>
				<li>
					The site’s code is free software under the GNU General Public License, version 3 or later,
					and its <a class="text-gold-light" href={SOURCE} rel="external">source</a> is public.
				</li>
				<li>
					The free code its pages are built with, and each one’s licence, are in its
					<a class="text-gold-light" href={NOTICES} rel="external">third-party notices</a>.
				</li>
				<li>
					These terms change when the site does, and their date above says when. What the site keeps
					about you is on <a class="text-gold-light" href={resolve('/privacy')}>Privacy</a>.
				</li>
			</ul>
		</section>

		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
