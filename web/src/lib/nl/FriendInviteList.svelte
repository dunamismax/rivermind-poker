<script lang="ts">
	// Invite friends to this table (P11.4), in the table's Invite menu: friends on the site
	// first, one tap each. A friend who muted the viewer is never shown the invite, and a
	// guest is told how to have friends (P4.5).
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { fetchFriends, inviteFriend } from './api.ts';
	import { friendLine } from './friends.ts';
	import type { Friend, FriendsResponse } from '#lib/protocol-v2.ts';

	let { tableId }: { tableId: string } = $props();

	let list = $state<FriendsResponse | null>(null);
	let error = $state<string | null>(null);
	let sent = $state<Set<string>>(new Set());
	const order = { playing: 1, online: 0, offline: 2 } as const;
	const friends = $derived(
		(list?.friends ?? [])
			.filter((f) => f.status === 'friends')
			.sort((a, b) => order[a.presence ?? 'offline'] - order[b.presence ?? 'offline'])
	);

	onMount(async () => {
		try {
			list = await fetchFriends();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	});

	async function invite(friend: Friend) {
		error = null;
		try {
			await inviteFriend(friend.ref, tableId);
			sent = new Set([...sent, friend.ref]);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	}
</script>

<div class="friend-invites grid w-full gap-3" role="group" aria-label="Invite friends">
	<span class="text-s text-paper-shade">Invite friends</span>
	{#if list?.unable}
		<span class="text-s text-haze">
			{list.unable} <a class="text-gold-light" href={resolve('/profile')}>Your profile</a>
		</span>
	{:else if list && friends.length === 0}
		<span class="text-s text-haze">
			No friends yet. <a class="text-gold-light" href={resolve('/friends')}>Add one</a>
		</span>
	{:else}
		<ul class="grid max-h-[220px] gap-2 overflow-y-auto">
			{#each friends as friend (friend.ref)}
				<li class="flex items-center justify-between gap-4">
					<span class="grid min-w-0">
						<span class="truncate text-paper">{friend.name}</span>
						<span class="text-xs text-haze">{friendLine(friend)}</span>
					</span>
					<button
						type="button"
						class="ui-btn small"
						disabled={sent.has(friend.ref)}
						onclick={() => invite(friend)}
					>
						{sent.has(friend.ref) ? 'Invited' : 'Invite'}
					</button>
				</li>
			{/each}
		</ul>
	{/if}
	{#if error}<span class="text-s text-red-light" role="alert">{error}</span>{/if}
</div>
