<script lang="ts">
	// Tournaments hub (`/tournaments`, P16.1, P16.2):
	// lists active SNGs/MTTs and upcoming scheduled recurring play-money MTTs, with
	// direct links into each tournament's dedicated lobby (`/tournaments/[id]`).
	import { onDestroy, onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import {
		ApiError,
		fetchTournamentDetail,
		fetchWallet,
		listScheduledTournaments,
		listTournaments,
		startSession
	} from '#lib/nl/api.ts';
	import TournamentDetailPanel from '#lib/nl/TournamentDetailPanel.svelte';
	import {
		buyInChoice,
		countdownText,
		prizeLine,
		recurrenceLabel,
		statusLine,
		structureLabel,
		TOURNAMENT_NOTE,
		type ScheduledTournamentView,
		type TournamentDetailResponse
	} from '#lib/nl/tournament.ts';
	import type { TableSummary } from '#lib/protocol-v2.ts';

	const REFRESH_MS = 5000;

	let selectedId = $state<string | null>(null);
	let invite = $state<string | null>(null);
	let detail = $state<TournamentDetailResponse | null>(null);
	let active = $state<TableSummary[]>([]);
	let scheduled = $state<ScheduledTournamentView[]>([]);
	let balance = $state<number | null>(null);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let now = $state(Date.now() / 1000);

	async function load(silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const loadCore = async () => {
				if (selectedId) {
					detail = await fetchTournamentDetail(selectedId, invite);
				} else {
					const [list, sched] = await Promise.all([
						listTournaments(),
						listScheduledTournaments().catch(() => [] as ScheduledTournamentView[])
					]);
					active = list;
					scheduled = sched;
				}
			};
			try {
				await loadCore();
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				await loadCore();
			}
			const wallet = await fetchWallet().catch(() => null);
			if (wallet) balance = wallet.balance;
			error = null;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			loading = false;
		}
	}

	let pollTimer: ReturnType<typeof setInterval> | undefined;
	let clockTimer: ReturnType<typeof setInterval> | undefined;

	onMount(() => {
		const params = new URLSearchParams(location.search);
		selectedId = params.get('id');
		invite = params.get('invite');
		void load();
		pollTimer = setInterval(() => {
			if (!document.hidden) void load(true);
		}, REFRESH_MS);
		clockTimer = setInterval(() => {
			now = Date.now() / 1000;
		}, 1000);
	});

	onDestroy(() => {
		clearInterval(pollTimer);
		clearInterval(clockTimer);
	});
</script>

<svelte:head>
	<title>{detail ? `${detail.name} · ` : ''}Tournaments · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small no-underline" href={resolve('/')}>← Lobby</a>
</SiteHeader>

<main class="mx-auto grid max-w-[1080px] gap-6 p-8 lt-640:px-4 lt-640:pt-4 lt-640:pb-8">
	{#if selectedId && detail}
		<TournamentDetailPanel {detail} {balance} {invite} onupdated={() => load(true)} />
	{:else}
		<section
			class="ui-panel grid gap-4 px-7 pt-6 pb-7 lt-600:px-4"
			aria-labelledby="tournaments-hub-title"
		>
			<div class="flex flex-wrap items-center justify-between gap-4">
				<h2 id="tournaments-hub-title" class="text-l text-gold text-shadow-ink">Tournaments</h2>
				<div class="flex flex-wrap gap-3">
					<button type="button" class="ui-btn small" onclick={() => void load()}>Refresh</button>
					<a class="ui-btn small amber no-underline" href={resolve('/')}>Create in lobby</a>
				</div>
			</div>
			<p class="text-s text-mist">{TOURNAMENT_NOTE}</p>
			{#if error}
				<p class="text-red-light" role="alert">{error}</p>
			{/if}

			{#if loading && active.length === 0 && scheduled.length === 0}
				<p class="text-s text-haze" role="status">Loading tournaments…</p>
			{:else}
				<div class="grid gap-5">
					<div class="grid gap-3">
						<h3 class="text-m text-gold-light">Active tournaments ({active.length})</h3>
						{#if active.length === 0}
							<p class="text-s text-haze">No active tournaments right now.</p>
						{:else}
							<ul class="grid gap-3">
								{#each active as t (t.table_id)}
									{@const info = t.tournament!}
									<li class="ui-inset flex flex-wrap items-center justify-between gap-4 px-5 py-4">
										<div class="grid min-w-0 gap-1">
											<span class="text-gold-light">{t.name}</span>
											<span class="text-s text-mist">{statusLine(info)}</span>
											<span class="text-xs text-mist">{prizeLine(info)}</span>
										</div>
										<div class="flex flex-wrap gap-2">
											<a
												class="ui-btn small blue no-underline"
												href={resolve('/tournaments/[id]', { id: t.table_id })}
											>
												Open lobby
											</a>
											{#if info.your_table || info.table_ids?.length || info.kind !== 'mtt'}
												<a
													class="ui-btn small no-underline"
													href="{resolve('/')}?table={encodeURIComponent(
														info.your_table ?? info.table_ids?.[0] ?? t.table_id
													)}"
												>
													{info.your_table ? 'My table' : 'Watch'}
												</a>
											{/if}
										</div>
									</li>
								{/each}
							</ul>
						{/if}
					</div>

					{#if scheduled.length > 0}
						<div class="grid gap-3">
							<h3 class="text-m text-gold-light">Scheduled MTTs ({scheduled.length})</h3>
							<ul class="grid gap-3">
								{#each scheduled as s (s.id)}
									{@const rem = Math.max(0, Math.round(s.next_start_at - now))}
									<li class="ui-inset flex flex-wrap items-center justify-between gap-4 px-5 py-4">
										<div class="grid min-w-0 gap-1">
											<div class="flex flex-wrap items-center gap-2">
												<span class="text-gold-light">{s.name}</span>
												<span class="rounded-[4px] bg-ink px-2 text-xs text-paper-shade">
													{recurrenceLabel(s.recurrence)}
												</span>
												<span class="rounded-[4px] bg-ink px-2 text-xs text-gold-light">
													{structureLabel(s.structure)}
												</span>
												{#if s.pko}
													<span class="rounded-[4px] bg-amber-deep px-2 text-xs text-gold-light">
														PKO
													</span>
												{/if}
											</div>
											<span class="text-s text-mist">
												{buyInChoice(s.buy_in)} · {s.field} players · {s.seats}-max · Starts in
												{countdownText(rem)}
											</span>
										</div>
										<div class="flex flex-wrap gap-2">
											{#if s.active_tournament_id}
												<a
													class="ui-btn small amber no-underline"
													href={resolve('/tournaments/[id]', { id: s.active_tournament_id })}
												>
													Open lobby
												</a>
											{:else}
												<span class="text-xs text-haze">Opens 30 min before start</span>
											{/if}
										</div>
									</li>
								{/each}
							</ul>
						</div>
					{/if}
				</div>
			{/if}
		</section>
	{/if}
</main>
