<script lang="ts">
	// Dedicated Tournament Lobby & Detail page (`/tournaments/[id]`, P16.1, P16.2).
	// Polls `GET /api/tournaments/:id` cleanly while active so players and railbirds
	// follow live blinds, chip standings, PKO bounties and MTT tables.
	import { onDestroy, onMount } from 'svelte';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { ApiError, fetchTournamentDetail, fetchWallet, startSession } from '#lib/nl/api.ts';
	import TournamentDetailPanel from '#lib/nl/TournamentDetailPanel.svelte';
	import type { TournamentDetailResponse } from '#lib/nl/tournament.ts';

	const REFRESH_MS = 5000;

	let detail = $state<TournamentDetailResponse | null>(null);
	let balance = $state<number | null>(null);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let invite = $state<string | null>(null);

	const tournamentId = $derived(page.params.id ?? '');

	async function load(silent = false) {
		const id = tournamentId;
		if (!id) return;
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			let data: TournamentDetailResponse;
			try {
				data = await fetchTournamentDetail(id, invite);
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				data = await fetchTournamentDetail(id, invite);
			}
			detail = data;
			error = null;
			const wallet = await fetchWallet().catch(() => null);
			if (wallet) balance = wallet.balance;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			loading = false;
		}
	}

	let timer: ReturnType<typeof setInterval> | undefined;

	onMount(() => {
		invite = new URLSearchParams(location.search).get('invite');
		void load();
		timer = setInterval(() => {
			if (document.hidden) return;
			if (detail && (detail.status === 'finished' || detail.status === 'cancelled')) return;
			void load(true);
		}, REFRESH_MS);
	});

	onDestroy(() => {
		clearInterval(timer);
	});
</script>

<svelte:head>
	<title>{detail ? `${detail.name} · ` : ''}Tournament · RiverMind Poker</title>
	<meta name="robots" content="noindex" />
</svelte:head>

<SiteHeader>
	<a class="ui-btn small no-underline" href={resolve('/')}>← Lobby</a>
</SiteHeader>

<main class="mx-auto grid max-w-[1080px] gap-6 p-8 lt-640:px-4 lt-640:pt-4 lt-640:pb-8">
	<div class="flex flex-wrap items-center justify-between gap-3">
		<div class="flex flex-wrap items-center gap-3">
			<a class="text-s text-gold-light hover:underline" href={resolve('/tournaments')}>
				All tournaments
			</a>
			{#if balance !== null}
				<span class="text-s text-mist">
					Wallet: <strong class="text-gold-light">{balance.toLocaleString('en-US')}</strong> play chips
				</span>
			{/if}
		</div>
		<button type="button" class="ui-btn small" onclick={() => void load()}>Refresh</button>
	</div>

	{#if loading && !detail}
		<p class="animate-wait text-center text-mist" role="status">Loading tournament…</p>
	{:else if error && !detail}
		<section class="ui-panel grid gap-4 px-7 py-6">
			<h2 class="text-l text-gold text-shadow-ink">Tournament unavailable</h2>
			<p class="text-red-light" role="alert">{error}</p>
			<div class="flex flex-wrap gap-3">
				<a class="ui-btn small amber no-underline" href={resolve('/')}>Back to lobby</a>
				<a class="ui-btn small no-underline" href={resolve('/tournaments')}>All tournaments</a>
			</div>
		</section>
	{:else if detail}
		<TournamentDetailPanel {detail} {balance} {invite} onupdated={() => load(true)} />
	{/if}
</main>
