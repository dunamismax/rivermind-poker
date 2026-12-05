<script lang="ts">
	// Your analytics (P11.3): the stats of /hands and more, from the same wallet hands: what
	// play has won hand by hand, 3-bets, showdowns, aggression by street, the figures by
	// position, the biggest pots won, runs of hands and play-money milestones.
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { ApiError, fetchAnalytics, startSession } from '#lib/nl/api.ts';
	import ResultsGraph from '#lib/nl/ResultsGraph.svelte';
	import { NO_STATS, practiceLine, statLines } from '#lib/nl/stats.ts';
	import {
		ANALYTICS_NOTE,
		ANALYTICS_TITLE,
		analyticsLines,
		BADGES_NOTE,
		BADGES_TITLE,
		NO_POTS,
		positionRows,
		potLine,
		POSITIONS_TITLE,
		POTS_TITLE,
		streakLines,
		streetRows,
		STREETS_TITLE
	} from '#lib/nl/analytics.ts';
	import type { AnalyticsResponse } from '#lib/protocol-v2.ts';

	let analytics = $state<AnalyticsResponse | null>(null);
	let error = $state<string | null>(null);
	const stats = $derived(analytics ? statLines(analytics.stats) : []);
	const more = $derived(analytics ? analyticsLines(analytics) : []);
	const positions = $derived(analytics ? positionRows(analytics) : []);
	const streets = $derived(analytics ? streetRows(analytics) : []);
	const streaks = $derived(analytics ? streakLines(analytics.streaks) : []);
	const pots = $derived(analytics?.biggest_pots ?? []);
	const badges = $derived(analytics?.badges ?? []);
	const practice = $derived(analytics ? practiceLine(analytics.stats) : null);

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';
	const heading = 'mb-4 text-m text-gold text-shadow-ink';
	const when = (at: number) =>
		new Date(at * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });

	onMount(async () => {
		try {
			try {
				analytics = await fetchAnalytics();
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				analytics = await fetchAnalytics();
			}
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	});
</script>

<svelte:head>
	<title>{ANALYTICS_TITLE} · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/leaderboard')}>Leaderboards</a>
	<a class="ui-btn small lt-460:hidden" href={resolve('/hands')}>Hands</a>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto grid max-w-[900px] gap-8 p-8 text-mist lt-600:p-4">
	<section class="intro {panel}">
		<h2 class={heading}>{ANALYTICS_TITLE}</h2>
		<p>{ANALYTICS_NOTE}{practice ? ` ${practice}` : ''}</p>
		{#if error}<p class="error mt-4 text-red-light" role="alert">{error}</p>{/if}
		{#if !analytics && !error}<p class="mt-4" role="status">Loading…</p>{/if}
	</section>

	{#if analytics}
		{#if analytics.stats.hands === 0}
			<section class={panel}><p>{NO_STATS}</p></section>
		{:else}
			<section class="figures {panel}" aria-label="Figures">
				<dl class="grid grid-cols-4 gap-4 lt-600:grid-cols-3 lt-460:grid-cols-2">
					{#each [...stats, ...more] as line (line.key)}
						<div class="ui-inset grid gap-1 px-4 py-3 text-center" title={line.about}>
							<dt class="text-s text-paper-shade">{line.label}</dt>
							<dd class="stat-{line.key} text-l text-paper">{line.value}</dd>
						</div>
					{/each}
				</dl>
			</section>

			<ResultsGraph points={analytics.graph} />

			<section class="positions {panel}" aria-label={POSITIONS_TITLE}>
				<h2 class={heading}>{POSITIONS_TITLE}</h2>
				<div class="overflow-x-auto">
					<table class="w-full text-left text-s">
						<thead class="text-paper-shade">
							<tr>
								<th scope="col" class="py-2 pr-4 font-[400]">Position</th>
								<th scope="col" class="py-2 pr-4 text-right font-[400]">Hands</th>
								<th scope="col" class="py-2 pr-4 text-right font-[400]">VPIP</th>
								<th scope="col" class="py-2 pr-4 text-right font-[400]">PFR</th>
								<th scope="col" class="py-2 text-right font-[400]">BB/100</th>
							</tr>
						</thead>
						<tbody class="text-paper">
							{#each positions as row (row.position)}
								<tr class="border-t-2 border-deep-slate">
									<th scope="row" class="py-2 pr-4 font-[400]">{row.name}</th>
									<td class="py-2 pr-4 text-right">{row.hands}</td>
									<td class="py-2 pr-4 text-right">{row.vpip}</td>
									<td class="py-2 pr-4 text-right">{row.pfr}</td>
									<td class="py-2 text-right">{row.bb}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			</section>

			<div class="grid grid-cols-2 gap-8 lt-600:grid-cols-1">
				<section class="streets {panel}" aria-label={STREETS_TITLE}>
					<h2 class={heading}>{STREETS_TITLE}</h2>
					<table class="w-full text-left text-s">
						<thead class="text-paper-shade">
							<tr>
								<th scope="col" class="py-2 pr-4 font-[400]">Street</th>
								<th scope="col" class="py-2 pr-4 text-right font-[400]">Seen</th>
								<th scope="col" class="py-2 text-right font-[400]" title="Aggression factor">AF</th>
							</tr>
						</thead>
						<tbody class="text-paper">
							{#each streets as row (row.street)}
								<tr class="border-t-2 border-deep-slate">
									<th scope="row" class="py-2 pr-4 font-[400]">{row.name}</th>
									<td class="py-2 pr-4 text-right">{row.seen}</td>
									<td class="py-2 text-right">{row.af}</td>
								</tr>
							{/each}
						</tbody>
					</table>
					<ul class="mt-6 grid gap-1 text-s">
						{#each streaks as line (line)}<li>{line}</li>{/each}
					</ul>
				</section>

				<section class="pots {panel}" aria-label={POTS_TITLE}>
					<h2 class={heading}>{POTS_TITLE}</h2>
					{#if pots.length === 0}
						<p class="text-s">{NO_POTS}</p>
					{:else}
						<ol class="grid gap-3">
							{#each pots as pot (pot.hand_id)}
								<li>
									<a
										class="ui-inset block px-4 py-3 text-s text-paper no-underline hover:text-gold-light"
										href="{resolve('/hands')}?hand={pot.hand_id}"
									>
										<span class="block text-green-light">
											{potLine(pot.pot, pot.net, pot.big_blind)}
										</span>
										<span class="text-paper-shade">{when(pot.at)} · blinds of {pot.big_blind}</span>
									</a>
								</li>
							{/each}
						</ol>
					{/if}
				</section>
			</div>
		{/if}

		<section class="badges {panel}" aria-label={BADGES_TITLE}>
			<h2 class={heading}>{BADGES_TITLE}</h2>
			<ul class="grid grid-cols-2 gap-4 lt-600:grid-cols-1">
				{#each badges as badge (badge.key)}
					<li
						class={['badge ui-inset px-4 py-3', badge.earned ? 'earned text-paper' : 'text-haze']}
					>
						<span class={['block', badge.earned ? 'text-gold-light' : 'text-haze']}>
							{badge.earned ? '★' : '☆'}
							{badge.title}<span class="sr-only">{badge.earned ? ', earned' : ', not yet'}</span>
						</span>
						<span class="text-s">{badge.about}</span>
					</li>
				{/each}
			</ul>
			<p class="mt-4 text-s text-haze">{BADGES_NOTE}</p>
		</section>
	{/if}
</main>
