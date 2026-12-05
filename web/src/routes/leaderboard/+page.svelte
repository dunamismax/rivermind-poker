<script lang="ts">
	// The leaderboards (P11.3): accounts ranked by what play won them at wallet tables over
	// the last 24 hours, the last 7 days or all time, by chips or big blinds per 100 hands,
	// a page at a time, with where this player stands and, if unlisted, why.
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { replaceState } from '$app/navigation';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import TournamentBoard from '#lib/nl/TournamentBoard.svelte';
	import { ApiError, fetchLeaderboard, startSession } from '#lib/nl/api.ts';
	import {
		entryValue,
		LEADERBOARD_NOTE,
		LEADERBOARD_TITLE,
		NO_ENTRIES,
		PERIOD_LABELS,
		RANK_LABELS,
		youLine
	} from '#lib/nl/analytics.ts';
	import type {
		LeaderboardPeriod,
		LeaderboardRank,
		LeaderboardResponse
	} from '#lib/protocol-v2.ts';

	const PERIODS: LeaderboardPeriod[] = ['day', 'week', 'all'];
	const RANKS: LeaderboardRank[] = ['net', 'bb'];

	let period = $state<LeaderboardPeriod>('week');
	let rank = $state<LeaderboardRank>('net');
	let board = $state<LeaderboardResponse | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	const entries = $derived(board?.entries ?? []);

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';

	async function load(page = 1) {
		loading = true;
		error = null;
		try {
			try {
				board = await fetchLeaderboard(period, rank, page);
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				board = await fetchLeaderboard(period, rank, page);
			}
			// The address keeps the board shown, for a reload or a link; not state the page reads.
			const query = [`period=${period}`, `rank=${rank}`];
			if (board.page > 1) query.push(`page=${board.page}`);
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			replaceState(`${resolve('/leaderboard')}?${query.join('&')}`, {});
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			loading = false;
		}
	}

	function choose(next: { period?: LeaderboardPeriod; rank?: LeaderboardRank }) {
		if (next.period) period = next.period;
		if (next.rank) rank = next.rank;
		void load(1);
	}

	onMount(() => {
		const params = new URLSearchParams(location.search);
		const p = params.get('period');
		const r = params.get('rank');
		if (p && (PERIODS as string[]).includes(p)) period = p as LeaderboardPeriod;
		if (r && (RANKS as string[]).includes(r)) rank = r as LeaderboardRank;
		void load(Number(params.get('page') ?? 1) || 1);
	});
</script>

<svelte:head>
	<title>{LEADERBOARD_TITLE} · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/stats')}>Your stats</a>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto grid max-w-[900px] gap-8 p-8 text-mist lt-600:p-4">
	<section class="intro {panel}">
		<h2 class="mb-4 text-l text-gold text-shadow-ink">{LEADERBOARD_TITLE}</h2>
		<p>{LEADERBOARD_NOTE}</p>
		<div class="mt-6 flex flex-wrap gap-6">
			<div class="flex flex-wrap gap-3" role="group" aria-label="Period">
				{#each PERIODS as p (p)}
					<button
						type="button"
						class="ui-btn small"
						aria-pressed={period === p}
						disabled={loading}
						onclick={() => choose({ period: p })}
					>
						{PERIOD_LABELS[p]}
					</button>
				{/each}
			</div>
			<div class="flex flex-wrap gap-3" role="group" aria-label="Rank by">
				{#each RANKS as r (r)}
					<button
						type="button"
						class="ui-btn small"
						aria-pressed={rank === r}
						disabled={loading}
						onclick={() => choose({ rank: r })}
					>
						{RANK_LABELS[r]}
					</button>
				{/each}
			</div>
		</div>
	</section>

	<section class="board {panel}" aria-label="{PERIOD_LABELS[period]}, by {RANK_LABELS[rank]}">
		{#if error}<p class="error mb-4 text-red-light" role="alert">{error}</p>{/if}
		{#if board}
			<p class="you mb-6 ui-inset px-4 py-3 text-s text-paper">{youLine(board.you, rank)}</p>
			{#if entries.length === 0}
				<p>{NO_ENTRIES}</p>
			{:else}
				<ol class="grid gap-2">
					{#each entries as entry (entry.place)}
						<li
							class={[
								'entry ui-inset grid grid-cols-[48px_minmax(0,1fr)_auto_120px] items-center gap-x-4 px-4 py-3 lt-460:grid-cols-[36px_minmax(0,1fr)_96px]',
								entry.you && 'you text-gold-light'
							]}
						>
							<span class="place text-right text-paper-shade">{entry.place}</span>
							<span class="name truncate">
								<a
									class="text-inherit no-underline hover:text-gold-light"
									href="{resolve('/player')}?name={encodeURIComponent(entry.name)}"
								>
									{entry.name}
								</a>{entry.you ? ' (you)' : ''}
							</span>
							<span class="hands text-s text-paper-shade lt-460:hidden">
								{entry.hands.toLocaleString('en-US')} hands
							</span>
							<span
								class={[
									'value text-right',
									(rank === 'net' ? entry.net : (entry.bb_per_100 ?? 0)) >= 0
										? 'text-green-light'
										: 'text-red-light'
								]}
							>
								{entryValue(entry, rank)}
							</span>
						</li>
					{/each}
				</ol>
				{#if board.pages > 1}
					<nav class="mt-6 flex items-center justify-between gap-4" aria-label="Pages">
						<button
							type="button"
							class="ui-btn small"
							disabled={loading || board.page <= 1}
							onclick={() => load(board!.page - 1)}
						>
							Previous
						</button>
						<span class="text-s">Page {board.page} of {board.pages}</span>
						<button
							type="button"
							class="ui-btn small"
							disabled={loading || board.page >= board.pages}
							onclick={() => load(board!.page + 1)}
						>
							Next
						</button>
					</nav>
				{/if}
			{/if}
			<p class="mt-6 text-s text-haze">
				A player needs {board.min_hands.toLocaleString('en-US')} hands in this period to be listed. Boards
				are worked out at most once a minute.
			</p>
		{:else if loading}
			<p role="status">Loading…</p>
		{/if}
	</section>
	<TournamentBoard {period} />
</main>
