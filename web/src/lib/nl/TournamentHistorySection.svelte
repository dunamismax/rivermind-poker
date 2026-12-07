<script lang="ts">
	// Individual tournament history rows + trophy summary (P15.2), shared by `/stats` and `/profile`.
	import type { TournamentHistoryResponse } from '#lib/protocol-v2.ts';
	import {
		NO_TOURNAMENT_HISTORY,
		TOURNAMENT_HISTORY_TITLE,
		tournamentHistoryRow
	} from './deep-analytics.ts';
	import { trophiesLine } from './tournament.ts';

	let {
		history,
		embedded = false
	}: {
		history: TournamentHistoryResponse;
		/** True inside ProfilePage's article panel; false for a standalone `/stats` panel. */
		embedded?: boolean;
	} = $props();

	const summary = $derived(trophiesLine(history.trophies));
	const rows = $derived(history.results.map(tournamentHistoryRow));
</script>

<section
	class={embedded
		? 'tournament-history mt-8'
		: 'tournament-history ui-panel px-8 pt-6 pb-8 lt-600:px-4'}
	aria-label={TOURNAMENT_HISTORY_TITLE}
>
	{#if embedded}
		<h3 class="mb-3 text-m text-gold-light">{TOURNAMENT_HISTORY_TITLE}</h3>
	{:else}
		<h2 class="mb-4 text-m text-gold text-shadow-ink">{TOURNAMENT_HISTORY_TITLE}</h2>
	{/if}
	{#if summary}
		<p class="trophies mb-4 text-s text-gold-light">{summary}</p>
	{/if}
	{#if rows.length === 0}
		<p class="text-s text-haze">{NO_TOURNAMENT_HISTORY}</p>
	{:else}
		<div class="overflow-x-auto">
			<table class="w-full text-left text-s">
				<thead class="text-paper-shade">
					<tr>
						<th scope="col" class="py-2 pr-3 font-[400]">Place</th>
						<th scope="col" class="py-2 pr-3 text-right font-[400]">Buy-in</th>
						<th scope="col" class="py-2 pr-3 text-right font-[400]">Prize</th>
						<th scope="col" class="py-2 pr-3 text-right font-[400]">Net</th>
						<th scope="col" class="py-2 text-right font-[400]">Date</th>
					</tr>
				</thead>
				<tbody class="text-paper">
					{#each rows as row (row.key)}
						<tr class="border-t-2 border-deep-slate">
							<th scope="row" class={['py-2 pr-3 font-[400]', row.won && 'text-gold-light']}>
								{row.placeLabel}
							</th>
							<td class="py-2 pr-3 text-right text-mist">{row.buyInLabel}</td>
							<td class={['py-2 pr-3 text-right', row.cashed ? 'text-green-light' : 'text-haze']}>
								{row.prizeLabel}
							</td>
							<td
								class={[
									'py-2 pr-3 text-right',
									row.net > 0
										? 'text-green-light'
										: row.net < 0
											? 'text-red-light'
											: 'text-paper-shade'
								]}
							>
								{row.netLabel}
							</td>
							<td class="py-2 text-right whitespace-nowrap text-haze">{row.dateLabel}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}
</section>
