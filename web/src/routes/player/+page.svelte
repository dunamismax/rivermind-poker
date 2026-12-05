<script lang="ts">
	// A player's public profile (P11.4), at /player?name=USERNAME: their username, a few
	// stats and their milestones, what the two of you have played together, and a friend
	// button. An account that hid itself shows only its name to anyone but its friends.
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import {
		acceptFriend,
		ApiError,
		askFriend,
		fetchProfile,
		removeFriend,
		startSession
	} from '#lib/nl/api.ts';
	import { HIDDEN_PROFILE, mutualLine, relationAction } from '#lib/nl/friends.ts';
	import { trophiesLine } from '#lib/nl/tournament.ts';
	import { statLines } from '#lib/nl/stats.ts';
	import type { PublicProfile } from '#lib/protocol-v2.ts';

	let profile = $state<PublicProfile | null>(null);
	let error = $state<string | null>(null);
	let busy = $state(false);
	let name = '';
	const action = $derived(profile ? relationAction(profile) : null);
	const mutual = $derived(profile ? mutualLine(profile) : null);
	const lines = $derived(
		profile?.stats
			? statLines({ ...profile.stats, net: 0, practice_hands: 0 }).filter((l) => l.key !== 'net')
			: []
	);

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';

	async function load() {
		try {
			profile = await fetchProfile(name);
		} catch (e) {
			if (e instanceof ApiError && e.status === 401) {
				await startSession();
				profile = await fetchProfile(name);
			} else {
				error = e instanceof Error ? e.message : String(e);
			}
		}
	}

	async function act() {
		if (!profile || !action) return;
		busy = true;
		error = null;
		try {
			if (action.kind === 'add') await askFriend(profile.name);
			else if (action.kind === 'accept') await acceptFriend(profile.ref);
			else await removeFriend(profile.ref);
			await load();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	onMount(() => {
		name = new URLSearchParams(location.search).get('name') ?? '';
		if (name) void load();
		else error = 'Whose profile? Open one from the leaderboards or your friends.';
	});
</script>

<svelte:head>
	<title>{profile ? profile.name : 'Player'} · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/friends')}>Friends</a>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto grid max-w-[760px] gap-8 p-8 text-mist lt-600:p-4">
	<section class="profile {panel}">
		{#if profile}
			<h2 class="mb-2 text-l text-gold text-shadow-ink">
				{profile.name}{profile.you ? ' (you)' : ''}
			</h2>
			{#if profile.since}
				<p class="text-s text-haze">
					Playing since {new Date(profile.since * 1000).toLocaleDateString('en-US', {
						year: 'numeric',
						month: 'long'
					})}
				</p>
			{/if}
			{#if profile.stats}
				<dl class="mt-6 grid grid-cols-4 gap-4 lt-460:grid-cols-2">
					{#each lines as line (line.key)}
						<div class="ui-inset grid gap-1 px-4 py-3 text-center" title={line.about}>
							<dt class="text-s text-paper-shade">{line.label}</dt>
							<dd class="text-l text-paper">{line.value}</dd>
						</div>
					{/each}
				</dl>
			{:else}
				<p class="mt-6">{HIDDEN_PROFILE}</p>
			{/if}
			{#if mutual}<p class="mutual mt-6 text-paper">{mutual}</p>{/if}
			{#if trophiesLine(profile.trophies)}
				<p class="trophies mt-6 text-gold-light">{trophiesLine(profile.trophies)}</p>
			{/if}
			{#if profile.badges.length}
				<ul class="mt-6 flex flex-wrap gap-3" aria-label="Milestones">
					{#each profile.badges as badge (badge.key)}
						<li class="ui-inset px-4 py-2 text-s text-gold-light" title={badge.about}>
							★ {badge.title}
						</li>
					{/each}
				</ul>
			{/if}
			{#if action}
				<p class="mt-8">
					<button type="button" class="ui-btn friend-action" disabled={busy} onclick={act}>
						{action.label}
					</button>
				</p>
			{/if}
		{:else if !error}
			<p role="status">Loading…</p>
		{/if}
		{#if error}<p class="error mt-4 text-red-light" role="alert">{error}</p>{/if}
	</section>
</main>
