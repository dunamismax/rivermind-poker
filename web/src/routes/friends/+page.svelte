<script lang="ts">
	// Friends (P11.4): add one by username, accept or decline a request, see where friends
	// are, open a friend's invite to their table, and remove a friend. Signing in and
	// choosing a username come first; the page says so.
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import {
		acceptFriend,
		ApiError,
		askFriend,
		dismissFriendInvite,
		fetchFriends,
		removeFriend,
		startSession,
		type ExtendedFriendsResponse
	} from '#lib/nl/api.ts';
	import {
		ADD_LABEL,
		FRIENDS_NOTE,
		FRIENDS_TITLE,
		friendLine,
		INVITES_TITLE,
		inviteText,
		NO_FRIENDS
	} from '#lib/nl/friends.ts';

	let list = $state<ExtendedFriendsResponse | null>(null);
	let error = $state<string | null>(null);
	let name = $state('');
	let busy = $state(false);
	let notice = $state<string | null>(null);
	const friends = $derived(list?.friends ?? []);
	const invites = $derived(list?.invites ?? []);

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';
	const heading = 'mb-4 text-m text-gold text-shadow-ink';

	async function run(task: () => Promise<ExtendedFriendsResponse>, done?: string) {
		busy = true;
		error = null;
		notice = null;
		try {
			list = await task();
			if (done) notice = done;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	async function add(event: SubmitEvent) {
		event.preventDefault();
		const asked = name.trim();
		if (!asked) return;
		await run(() => askFriend(asked), `Asked ${asked} to be your friend.`);
		if (!error) name = '';
	}

	onMount(async () => {
		try {
			list = await fetchFriends();
		} catch (e) {
			if (e instanceof ApiError && e.status === 401) {
				await startSession();
				list = await fetchFriends();
			} else {
				error = e instanceof Error ? e.message : String(e);
			}
		}
	});
</script>

<svelte:head>
	<title>{FRIENDS_TITLE} · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/clubs')}>Clubs</a>
	<a class="ui-btn small lt-460:hidden" href={resolve('/profile')}>Your profile</a>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto grid max-w-[760px] gap-8 p-8 text-mist lt-600:p-4">
	<section class="intro {panel}">
		<h2 class="mb-4 text-l text-gold text-shadow-ink">{FRIENDS_TITLE}</h2>
		<p>{FRIENDS_NOTE}</p>
		{#if list?.unable}
			<p class="unable mt-4 text-paper">
				{list.unable}
				<a class="text-gold-light" href={resolve('/profile')}>Your profile</a>
			</p>
		{:else if list}
			<form class="mt-6 flex flex-wrap items-end gap-4" onsubmit={add}>
				<label class="grid gap-1">
					<span class="text-s text-haze">{ADD_LABEL}</span>
					<input
						class="ui-field"
						name="friend"
						autocapitalize="off"
						autocomplete="off"
						spellcheck="false"
						maxlength="20"
						required
						bind:value={name}
					/>
				</label>
				<button type="submit" class="ui-btn add" disabled={busy}>Add friend</button>
			</form>
		{/if}
		{#if error}<p class="error mt-4 text-red-light" role="alert">{error}</p>{/if}
		{#if notice}<p class="notice mt-4 text-paper" role="status">{notice}</p>{/if}
	</section>

	{#if invites.length}
		<section class="invites {panel}" aria-label={INVITES_TITLE}>
			<h2 class={heading}>{INVITES_TITLE}</h2>
			<ul class="grid gap-3">
				{#each invites as invite (invite.code)}
					<li class="invite ui-inset flex flex-wrap items-center justify-between gap-4 px-4 py-3">
						<span class="min-w-0 flex-[1_1_260px] text-paper">{inviteText(invite)}</span>
						<span class="flex gap-3">
							<a class="ui-btn small gold" href="{resolve('/')}?invite={invite.code}">Join</a>
							<button
								type="button"
								class="ui-btn small"
								disabled={busy}
								onclick={() => run(() => dismissFriendInvite(invite.code))}
							>
								Dismiss
							</button>
						</span>
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	{#if list && !list.unable}
		<section class="list {panel}" aria-label="Your friends">
			{#if friends.length === 0}
				<p>{NO_FRIENDS}</p>
			{:else}
				<ul class="grid gap-3">
					{#each friends as friend (friend.ref)}
						<li class="friend ui-inset flex flex-wrap items-center justify-between gap-4 px-4 py-3">
							<span class="grid min-w-0 flex-[1_1_220px] gap-1">
								<a
									class="name truncate text-paper no-underline hover:text-gold-light"
									href="{resolve('/player')}?name={encodeURIComponent(friend.name)}"
								>
									{friend.name}
								</a>
								<span
									class={[
										'text-s',
										friend.presence === 'offline' || friend.presence === null
											? 'text-haze'
											: 'text-green-light'
									]}
								>
									{friendLine(friend)}
								</span>
							</span>
							<span class="flex flex-wrap gap-3">
								{#if friend.status === 'friends' && friend.table_id}
									<a
										class="ui-btn small gold watch-friend"
										href="{resolve('/')}?table={encodeURIComponent(friend.table_id)}"
									>
										Watch / Join
									</a>
								{/if}
								{#if friend.status === 'incoming'}
									<button
										type="button"
										class="ui-btn small green"
										disabled={busy}
										onclick={() =>
											run(() => acceptFriend(friend.ref), `You and ${friend.name} are friends.`)}
									>
										Accept
									</button>
								{/if}
								<button
									type="button"
									class="ui-btn small"
									disabled={busy}
									onclick={() => run(() => removeFriend(friend.ref))}
								>
									{friend.status === 'friends'
										? 'Remove'
										: friend.status === 'incoming'
											? 'Decline'
											: 'Cancel'}
								</button>
							</span>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/if}
</main>
