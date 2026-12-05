<script lang="ts">
	// The Sit & Go leaderboard (P11.6): accounts with a username, by what tournaments won
	// them less what they paid to enter over the period, then wins. Play chips only (D-1).
	import { resolve } from '$app/paths';
	import type { LeaderboardPeriod, TournamentBoardResponse } from '../protocol-v2.ts';
	import { fetchTournamentBoard } from './api.ts';

	let { period }: { period: LeaderboardPeriod } = $props();
	let board = $state<TournamentBoardResponse | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		const asked = period;
		let stale = false;
		fetchTournamentBoard(asked)
			.then((read) => {
				if (!stale) board = read;
			})
			.catch((e: unknown) => {
				if (!stale) error = e instanceof Error ? e.message : String(e);
			});
		return () => {
			stale = true;
		};
	});

	const signed = (n: number) =>
		n > 0 ? `+${n.toLocaleString('en-US')}` : n.toLocaleString('en-US');
</script>

<section
	class="tournament-board ui-panel mt-8 px-8 pt-6 pb-8 lt-600:px-4"
	aria-labelledby="tournament-board-title"
>
	<h2 id="tournament-board-title" class="text-l text-gold text-shadow-ink">Sit &amp; Go</h2>
	<p class="mt-2 text-s text-haze">
		Prizes less entries in play chips, then wins. Free tournaments count their places alone.
	</p>
	{#if error}
		<p class="error mt-4 text-red-light" role="alert">{error}</p>
	{:else if board === null}
		<p class="mt-4" role="status">Loading…</p>
	{:else if !board.entries.length}
		<p class="empty mt-4 text-paper-shade">
			No accounts have played a Sit &amp; Go in this period.
		</p>
	{:else}
		<ol class="mt-4 grid gap-2">
			{#each board.entries as entry (entry.rank)}
				<li
					class={[
						'ui-inset grid grid-cols-[48px_minmax(0,1fr)_auto_120px] items-center gap-x-4 px-4 py-3 lt-460:grid-cols-[36px_minmax(0,1fr)_96px]',
						entry.you && 'you text-gold-light'
					]}
				>
					<span class="text-right text-paper-shade">{entry.rank}</span>
					<span class="truncate">
						<a
							class="text-inherit no-underline hover:text-gold-light"
							href="{resolve('/player')}?name={encodeURIComponent(entry.name)}"
						>
							{entry.name}
						</a>{entry.you ? ' (you)' : ''}
					</span>
					<span class="text-s text-paper-shade lt-460:hidden">
						{entry.wins} of {entry.played} won
					</span>
					<span class={['text-right', entry.net >= 0 ? 'text-green-light' : 'text-red-light']}>
						{signed(entry.net)}
					</span>
				</li>
			{/each}
		</ol>
	{/if}
	{#if board && !board.listed}
		<p class="mt-4 text-s text-haze">
			Only accounts with a username are listed; guests and hidden accounts never are.
		</p>
	{/if}
</section>
