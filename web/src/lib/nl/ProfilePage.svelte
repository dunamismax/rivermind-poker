<script lang="ts">
	// Your profile (P11.1, from P5D.11's “Your guest”): who this browser plays as, a guest
	// or an account; signing in with Google, which keeps the guest's chips, hands and stats
	// as the account's; the account's username; signing out; and deleting the guest or the
	// account and their data, as App Review's guideline 5.1.1(v) asks of the app and the
	// site alike. Served at /profile, and at /guest for the links made before it.
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { turnOff } from './push.ts';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import {
		deleteGuest,
		fetchAccount,
		fetchTournamentHistory,
		fetchWallet,
		googleSignInHref,
		setListed,
		setUsername,
		signOut,
		startSession
	} from '#lib/nl/api.ts';
	import { playerNotes } from '#lib/nl/notes.svelte.ts';
	import TournamentHistorySection from '#lib/nl/TournamentHistorySection.svelte';
	import type {
		AccountResponse,
		SessionResponse,
		TournamentHistoryResponse,
		WalletResponse
	} from '#lib/protocol-v2.ts';
	import { netLine, reloadedLine } from '#lib/nl/reload.ts';

	let guest = $state<SessionResponse | null>(null);
	let account = $state<AccountResponse | null>(null);
	/** The bankroll (P11.2): what play won or lost, apart from the free chips. */
	let wallet = $state<WalletResponse | null>(null);
	/** Finished tournaments and trophy summary (P11.6, P15.2). */
	let tournamentHistory = $state<TournamentHistoryResponse | null>(null);
	let error = $state<string | null>(null);
	/** What came back from a sign-in, shown once. */
	let notice = $state<string | null>(null);
	/** The first press asks again; the second deletes. */
	let confirming = $state(false);
	let deleting = $state(false);
	/** What the server said once the player was deleted: erased, or waiting on a hand. */
	let done = $state<{ erased: boolean; account: boolean } | null>(null);
	let chosen = $state('');
	let saving = $state(false);
	let usernameError = $state<string | null>(null);
	let usernameSaved = $state(false);
	let signingOut = $state(false);
	let listing = $state(false);

	/** Show or hide the account on the leaderboards and its profile (P11.3). */
	async function toggleListed() {
		if (!account) return;
		listing = true;
		error = null;
		try {
			account = await setListed(!(account.listed ?? true));
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			listing = false;
		}
	}

	const heading = 'mt-8 mb-3 text-m text-gold-light';
	const list = 'list-disc pl-10 [&>li+li]:mt-2';
	const signedIn = $derived(account?.signed_in ?? false);
	const offered = $derived((account?.sign_in ?? []).includes('google'));
	const what = $derived(signedIn ? 'account' : 'guest');

	const SIGNED_IN: Record<string, string> = {
		upgraded:
			'You are signed in. Your guest is now your account: its chips, hands and stats go with you to any device you sign in on.',
		returning: 'You are signed in, and play as your account on this device.',
		new: 'You are signed in to a new account.'
	};
	const SIGN_IN_ERRORS: Record<string, string> = {
		cancelled: 'Signing in was cancelled. You still play as before.',
		expired: 'That sign-in took too long or began in another tab. Try again.',
		unavailable: 'Signing in is not offered on this server.',
		failed: 'Signing in with Google did not work. Try again in a moment.'
	};

	onMount(async () => {
		const params = page.url.searchParams;
		const outcome = params.get('signed_in');
		const failure = params.get('sign_in_error');
		if (outcome || failure) {
			if (outcome) notice = SIGNED_IN[outcome] ?? SIGNED_IN.returning;
			if (failure) error = SIGN_IN_ERRORS[failure] ?? SIGN_IN_ERRORS.failed;
			// Shown once: the address loses what the sign-in added to it.
			replaceState(page.url.pathname === '/guest' ? resolve('/guest') : resolve('/profile'), {});
		}
		await load();
	});

	async function load() {
		try {
			guest = await startSession();
			account = await fetchAccount();
			chosen = account.username ?? '';
			wallet = await fetchWallet().catch(() => null);
			tournamentHistory = await fetchTournamentHistory().catch(() => null);
			// Automatically import local guest notes into a signed-in account (P14.2).
			void playerNotes.sync(account.signed_in).catch(() => null);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	}

	async function saveUsername(event: SubmitEvent) {
		event.preventDefault();
		saving = true;
		usernameError = null;
		usernameSaved = false;
		try {
			account = await setUsername(chosen.trim());
			chosen = account.username ?? '';
			if (guest) guest = { ...guest, name: account.name, username: account.username };
			usernameSaved = true;
		} catch (e) {
			usernameError = e instanceof Error ? e.message : String(e);
		} finally {
			saving = false;
		}
	}

	async function leave(everywhere: boolean) {
		signingOut = true;
		error = null;
		try {
			// Signed out, this browser is told nothing more for the account (P11.5).
			await turnOff().catch(() => null);
			await signOut(everywhere);
			notice = everywhere
				? 'You are signed out on every device. This browser now plays as a new guest.'
				: 'You are signed out. This browser now plays as a new guest; sign in again to play as your account.';
			await load();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			signingOut = false;
		}
	}

	async function remove() {
		deleting = true;
		error = null;
		try {
			const wasAccount = signedIn;
			await turnOff().catch(() => null);
			done = { ...(await deleteGuest()), account: wasAccount };
			playerNotes.clearLocal();
			guest = null;
			account = null;
			tournamentHistory = null;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			deleting = false;
			confirming = false;
		}
	}

	function date(seconds: number): string {
		return new Date(seconds * 1000).toLocaleDateString('en-US', {
			year: 'numeric',
			month: 'long',
			day: 'numeric'
		});
	}
</script>

<svelte:head>
	<title>Your profile · RiverMind Poker</title>
	<meta name="robots" content="noindex" />
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist lt-600:px-6">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">Your profile</h2>
		{#if done}
			<div class="deleted" role="status">
				<p class="text-paper">
					{done.account ? 'Your account has been deleted.' : 'Your guest has been deleted.'}
				</p>
				<p class="mt-3">
					{#if done.erased}
						Its chips, its hands and everything else it had are gone.
					{:else}
						It was in a hand that is still being played. It checks or folds until the hand ends, and
						then its chips and everything else it had are gone.
					{/if}
				</p>
				<p class="mt-6">
					<a class="ui-btn gold" href={resolve('/')}>Play as a new guest</a>
				</p>
			</div>
		{:else}
			{#if notice}<p class="notice mb-5 text-paper" role="status">{notice}</p>{/if}
			{#if signedIn}
				<p class="lead text-paper">
					You are signed in with Google. Sign in the same way in any browser, or in the iPhone app,
					to play as you there, with the same chips, hands and stats.
				</p>
			{:else}
				<p class="lead text-paper">
					You play as a guest, with no account and no sign-in. This browser keeps your guest in a
					cookie; another browser, or the iPhone app, is a guest of its own.
				</p>
			{/if}
			{#if guest && account}
				<p class="who ui-inset mt-6 grid gap-1 px-6 py-4">
					<span class="text-s text-haze">You play as</span>
					<strong class="name text-m text-gold">{account.name}</strong>
					<span class="text-s text-haze">
						with {guest.balance.toLocaleString('en-US')} play chips{#if signedIn && account.since},
							an account since {date(account.since)}{/if}
					</span>
				</p>
				{#if wallet?.bankroll}
					{@const bankroll = wallet.bankroll}
					<section class="bankroll mt-6" aria-labelledby="bankroll">
						<h3 id="bankroll" class={heading}>Your bankroll</h3>
						<p class="net text-paper">{netLine(bankroll)}</p>
						<p class="reloaded mt-2 text-s text-haze">{reloadedLine(bankroll)}</p>
						{#if bankroll.chips_in_play > 0}
							<p class="mt-2 text-s text-haze">
								{bankroll.chips_in_play.toLocaleString('en-US')} of your chips are at tables now.
							</p>
						{/if}
					</section>
				{/if}
				<p class="mt-4 flex flex-wrap gap-x-6 gap-y-2">
					<a class="text-gold-light" href={resolve('/hands')}>Your hands</a>
					<a class="text-gold-light" href={resolve('/stats')}>Your stats and graph</a>
					<a class="text-gold-light" href={resolve('/leaderboard')}>Leaderboards</a>
				</p>
				{#if tournamentHistory && (tournamentHistory.results.length > 0 || tournamentHistory.trophies.played > 0)}
					<TournamentHistorySection history={tournamentHistory} embedded />
				{/if}
			{:else if !error}
				<p class="mt-6" role="status">Loading your profile…</p>
			{/if}

			{#if account && !signedIn && offered}
				<section aria-labelledby="sign-in">
					<h3 id="sign-in" class={heading}>Sign in</h3>
					<p>Signing in is optional; you can always play as a guest. With an account you:</p>
					<ul class="{list} my-4">
						<li>keep this guest's chips, hands and stats, now as your account's;</li>
						<li>play as you on any browser or in the iPhone app, by signing in there;</li>
						<li>choose a username that others see at the table.</li>
					</ul>
					<p class="text-s text-paper-shade">
						The site asks Google only for an account number that tells your account apart. It never
						sees your email address, your name or your picture. Signing in on a device that already
						has a guest of its own leaves that guest as it is; nothing is merged and no chips move.
					</p>
					<p class="mt-6">
						<!-- The API's sign-in route, not a page: the browser goes there itself. -->
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
						<a class="ui-btn gold google" href={googleSignInHref('/profile')} data-sveltekit-reload>
							Sign in with Google
						</a>
					</p>
				</section>
			{/if}

			{#if account && signedIn}
				<section aria-labelledby="username">
					<h3 id="username" class={heading}>Your username</h3>
					<p>
						Others see it at the table and in their hands. It has 3 to 20 letters, digits and
						underscores, starts with a letter, and is yours alone, whatever its capitals. After a
						change you can change it again in 30 days; changing only its capitals is always fine.
					</p>
					<form class="mt-4 flex flex-wrap items-end gap-4" onsubmit={saveUsername}>
						<label class="grid gap-1">
							<span class="text-s text-haze">Username</span>
							<input
								class="ui-field"
								name="username"
								autocomplete="username"
								autocapitalize="off"
								spellcheck="false"
								minlength="3"
								maxlength="20"
								required
								bind:value={chosen}
							/>
						</label>
						<button type="submit" class="ui-btn save" disabled={saving}>
							{account.username ? 'Change username' : 'Choose username'}
						</button>
					</form>
					{#if usernameError}
						<p class="username-error mt-3 text-red-light" role="alert">{usernameError}</p>
					{:else if usernameSaved}
						<p class="mt-3 text-paper" role="status">Saved. You play as {account.name}.</p>
					{:else if account.username_change_at}
						<p class="mt-3 text-s text-haze">
							You can choose another username from {date(account.username_change_at)}.
						</p>
					{/if}
				</section>

				<section aria-labelledby="listed">
					<h3 id="listed" class={heading}>Leaderboards</h3>
					<p>
						With a username, you are listed on the leaderboards once you have played enough hands,
						and others can see your profile: your username, a few stats and your milestones. You can
						hide both; you keep your own stats either way.
					</p>
					<p class="listed-state mt-4 text-paper">
						{account.listed === false
							? 'You are hidden from the leaderboards and from others.'
							: account.username
								? 'You are shown on the leaderboards and to others.'
								: 'Choose a username to be listed.'}
					</p>
					<p class="mt-4">
						<button
							type="button"
							class="ui-btn listed-toggle"
							disabled={listing}
							onclick={toggleListed}
						>
							{account.listed === false ? 'Show me' : 'Hide me'}
						</button>
					</p>
				</section>

				<section aria-labelledby="sign-out">
					<h3 id="sign-out" class={heading}>Sign out</h3>
					<p>
						Signing out leaves your account as it is; this browser then plays as a new guest until
						you sign in again. Signing out everywhere also signs out every other browser and the
						app.
					</p>
					<div class="mt-6 flex flex-wrap gap-4">
						<button
							type="button"
							class="ui-btn sign-out"
							disabled={signingOut}
							onclick={() => leave(false)}
						>
							Sign out
						</button>
						<button
							type="button"
							class="ui-btn sign-out-everywhere"
							disabled={signingOut}
							onclick={() => leave(true)}
						>
							Sign out everywhere
						</button>
					</div>
				</section>
			{/if}

			<section aria-labelledby="delete">
				<h3 id="delete" class={heading}>Delete your {what}</h3>
				<p>Deleting your {what} removes it and everything it has, for good:</p>
				<ul class="{list} my-4">
					<li>its name, its play chips and their history;</li>
					<li>the hands it played, from your list of hands;</li>
					<li>the people it muted or blocked, and its reports.</li>
					{#if signedIn}<li>its link to your Google account, and its username.</li>{/if}
				</ul>
				<p>
					In the hands of the others who played with it, its seat shows as “Former guest”, so they
					can still replay their own hands. If it is in a hand when you delete it, it checks or
					folds until that hand ends. Afterwards this browser starts again as a new guest{#if signedIn},
						and signing in with the same Google account makes a new, empty account{/if}.
				</p>
				{#if error}<p class="error mt-4 text-red-light" role="alert">{error}</p>{/if}
				<div class="actions mt-6 flex flex-wrap gap-4">
					{#if confirming}
						<button type="button" class="ui-btn red confirm" disabled={deleting} onclick={remove}>
							Delete it for good
						</button>
						<button
							type="button"
							class="ui-btn keep"
							disabled={deleting}
							onclick={() => (confirming = false)}
						>
							Keep my {what}
						</button>
					{:else}
						<button
							type="button"
							class="ui-btn red start"
							disabled={guest === null}
							onclick={() => (confirming = true)}
						>
							Delete my {what}
						</button>
					{/if}
				</div>
			</section>
		{/if}
		<PolicyLinks />
	</article>
</main>
