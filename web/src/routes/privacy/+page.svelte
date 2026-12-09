<script lang="ts">
	// The privacy policy (P5D.15, brought forward from P6.7): everything the site and the
	// app keep, for how long and why, as docs/ios.md lists what the app sends. The facts
	// it states are in policies.ts, which a test holds to the code.
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import {
		ACCESS_LOG_DAYS,
		POLICIES_UPDATED,
		SESSION_DAYS,
		SOURCE,
		USERNAME_COOLDOWN_DAYS,
		FRIEND_INVITE_MINUTES
	} from '#lib/nl/policies.ts';

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	const list = 'list-disc pl-10 [&>li+li]:mt-3';
</script>

<PageMeta path="/privacy" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Privacy</h2>
		<p class="lead text-paper">
			RiverMind Poker is a free game of no-limit hold’em for play chips, run by one person on a
			server of their own. Accounts are optional, and it has no ads and no trackers, and it never
			sells or shares what it keeps. This page lists everything it keeps, in the browser and in the
			iPhone app, for how long, and why.
		</p>
		<p class="mt-4 text-s text-haze">Last changed {POLICIES_UPDATED}.</p>

		<section aria-labelledby="guest">
			<h3 id="guest" class={heading}>Your guest</h3>
			<p>You play as a guest, with no sign-in, no email address and no password. The site keeps:</p>
			<ul class="{list} my-4">
				<li>
					a random id for the guest, the name the site gave it, when it was made and last seen, its
					play-chip balance and every change to that balance;
				</li>
				<li>
					the hands it was dealt into: its cards, the board, every action and the hands shown at
					showdown, so that you and the others at the table can replay them;
				</li>
				<li>
					the people it muted or blocked, the reports it made and the reports made about it, with
					the table and hand each one names;
				</li>
				<li>
					for safety, a note when two guests sit at one table from the same network, and with each
					report a note of the network it came from. Both hold a keyed hash of the network address,
					never the address itself. They help spot people playing together against others and stop
					one person reporting someone many times over.
				</li>
			</ul>
			<p>
				Your browser keeps a cookie that says which guest you are, signed so that nobody else can
				make one. It lasts {SESSION_DAYS} days after your last visit. In the iPhone app the same value
				is kept in the phone’s Keychain instead. Your settings (the card back, the table’s speed, sounds
				and keys, and voice’s settings) stay in your browser’s own storage and are never sent to the site.
			</p>
		</section>

		<section aria-labelledby="account">
			<h3 id="account" class={heading}>Signing in with Google or Apple (optional)</h3>
			<p>
				You never have to sign in. If you choose to sign in with Google, your guest becomes your
				account, so that you can play as you on any browser and in the iPhone app. Then:
			</p>
			<ul class="{list} my-4">
				<li>
					The site asks Google only for the <code>openid</code> scope. Google tells it an account number
					that tells your Google account apart, and nothing else: the site never sees your email address,
					your name or your picture, and never asks Google for them.
				</li>
				<li>
					The site keeps that number, linked to your account, and when the account was made. Your
					account keeps everything your guest kept: its chips, hands, stats, mutes, blocks and
					reports.
				</li>
				<li>
					If you choose a username, the site keeps it and when it last changed (a username can
					change once every {USERNAME_COOLDOWN_DAYS} days), and others see it at the table and in their
					hands. Before you choose one, others see your guest’s name.
				</li>
				<li>
					Signing in on a device that already has a guest of its own leaves that guest as it is:
					players are never merged, and no chips move between them.
				</li>
				<li>
					While you sign in, Google’s own sign-in page is shown by Google, under Google’s privacy
					policy. The site loads nothing from Google on its other pages.
				</li>
				<li>
					In the iPhone app you may sign in with Apple instead. The app asks Apple for no name and
					no email address, so Apple tells the site only an account number for your Apple Account.
					The site keeps that number and a token Apple gives it, which it uses for one thing: to
					tell Apple to end the sign-in when you delete your account. An account made with Apple
					signs in from the app.
				</li>
			</ul>
			<p>
				Signing out ends the session on that device. Signing out everywhere ends it on every device.
			</p>
		</section>

		<section aria-labelledby="social">
			<h3 id="social" class={heading}>Leaderboards, profiles and friends (accounts only)</h3>
			<ul class={list}>
				<li>
					Guests are never on a leaderboard and have no profile others can open. An account with a
					username is listed once it has played enough hands at wallet tables in a period, by its
					username, its hands and what play won it (never its free chips). Bots are never listed.
				</li>
				<li>
					Others can open an account’s profile by its username: the username, the month it was made,
					its hands, VPIP, PFR and big blinds per 100 hands, the milestones it has earned, and how
					many hands the two of them have played together.
				</li>
				<li>
					An account can hide itself on its profile page: it then leaves the leaderboards, and only
					its friends see more of its profile than its username. Its own stats are kept either way.
				</li>
				<li>
					Friends are by username, and only when both agree. The site keeps who asked whom and when,
					until either removes the friendship. Friends see whether the other is away, on the site or
					at a table, with that table’s name unless it is private.
				</li>
				<li>
					A friend’s invite to a table is kept in the server’s memory alone, for
					{FRIEND_INVITE_MINUTES} minutes. Blocking someone ends a friendship and its invites, and a friend
					who muted you is never shown your invites.
				</li>
				<li>
					Sit &amp; Go tournaments: the site keeps each finish of a guest or account that played one
					(the tournament, the place, the number who played, the buy-in and the prize, in play
					chips). They make your tournament record, which your profile shows to those who may see
					it, and the tournament leaderboard, which lists accounts with a username alone, by what
					tournaments won them less what they paid to enter.
				</li>
				<li>
					Notifications, only if you turn them on in a browser's settings: the site keeps that
					browser's push address and the keys to seal messages to it, and which notifications you
					chose, until you turn them off there, sign out everywhere, the browser's push service says
					the address is gone, or you delete your guest or account. Each message is sealed so that
					only your browser can read it; its push service (your browser maker's) sees only that one
					was sent.
				</li>
				<li>
					Notifications in the iPhone app, only if you turn them on in its settings: the site keeps
					that phone's device token and which notifications you chose, until you turn them off, sign
					out, Apple says the token is gone, or you delete your guest or account. Apple's push
					service carries each one and sees what it says (a turn running out, a friend request or an
					invite, with a player's or table's name).
				</li>
			</ul>
		</section>

		<section aria-labelledby="voice">
			<h3 id="voice" class={heading}>Table voice</h3>
			<ul class={list}>
				<li>
					Voice is opt-in. The microphone is asked for only when you choose to join voice at a
					table, and used only while you are in it.
				</li>
				<li>
					It is end-to-end encrypted: your browser or the app seals your audio before it leaves, and
					only the people in voice at your table can open it. The voice server passes on sealed
					audio it cannot decrypt, and is never told who is speaking or how loudly.
				</li>
				<li>
					Nothing said in voice is recorded, transcribed or stored, by the site or anyone else it
					works with. While you are in voice the voice server knows which seat you are in and your
					network address, which it needs to deliver the audio; its log holds only counts, durations
					and errors.
				</li>
			</ul>
		</section>

		<section aria-labelledby="logs">
			<h3 id="logs" class={heading}>The server’s logs</h3>
			<p>
				The web server records each request’s network address, time, page and browser in its access
				log, to keep the site running and to stop abuse. The log is deleted after {ACCESS_LOG_DAYS} days.
				The game’s own logs hold no network addresses.
			</p>
		</section>

		<section aria-labelledby="app">
			<h3 id="app" class={heading}>In the iPhone app</h3>
			<ul class={list}>
				<li>
					The app keeps what a browser keeps, and nothing more: the guest or account’s session in
					the Keychain, and your settings (card back, sounds, haptics, voice) on the phone.
				</li>
				<li>
					It tells the server its build number, which is the same for every copy of that build, so
					that the site can count how many people play from the app and keep older builds working.
					It identifies nobody.
				</li>
				<li>
					It contains no analytics, advertising, attribution or crash-reporting code from anyone. If
					you choose to share crash reports with developers in your iPhone’s settings, Apple passes
					them on.
				</li>
				<li>
					The app’s guest is not your browser’s: each has its own name and chips, unless you sign in
					to the same account in both. Signing in with Google in the app opens Google’s page in
					Apple’s own sign-in sheet, and signing in with Apple uses Apple’s own sheet; the app never
					sees either password.
				</li>
			</ul>
		</section>

		<section aria-labelledby="never">
			<h3 id="never" class={heading}>What it never does</h3>
			<ul class={list}>
				<li>
					No ads, no tracking across other sites or apps, and no third-party scripts, fonts or
					images: every page is served by this site alone.
				</li>
				<li>Nothing is sold, and nothing is shared with anyone else.</li>
				<li>
					Chips can never be bought, so the site never asks for payment details. It never asks for
					your real name, email address, phone number or location, and does not get them from Google
					or Apple.
				</li>
			</ul>
		</section>

		<section aria-labelledby="keeping">
			<h3 id="keeping" class={heading}>How long, and deleting it</h3>
			<p>
				Your guest or account and what it has are kept until you delete it.
				<a class="text-gold-light" href={resolve('/profile')}>Your profile</a> (in the app, “Delete this
				guest” or “Delete this account” in the lobby) deletes it and everything it has, for good: its
				name and username, chips and their history, its hands, its tournament finishes, mutes, blocks
				and reports, its friends, and its link to your Google or Apple account (and, for Apple, tells
				Apple to end the sign-in). In the hands of the others who played with it, its seat shows as “Former
				guest”, so they can still replay their own hands. Signing in with the same Google or Apple account
				afterwards makes a new, empty account.
			</p>
		</section>

		<section aria-labelledby="ages">
			<h3 id="ages" class={heading}>Ages</h3>
			<p>
				Table voice is for adults (18 or older). RiverMind Poker is not meant for children and does
				not knowingly keep anything about anyone under 13.
			</p>
		</section>

		<section aria-labelledby="changes">
			<h3 id="changes" class={heading}>Changes and questions</h3>
			<p>
				This page changes when the site does, and its date above says when. The site’s code is
				public, with every change to this page in its
				<a class="text-gold-light" href={SOURCE} rel="external">history</a>. For a question about
				privacy, see <a class="text-gold-light" href={resolve('/support')}>Support</a>.
			</p>
		</section>

		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
