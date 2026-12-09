<script lang="ts">
	// Your analytics (P11.3, P15.2): deep leak analytics from your wallet hands —
	// filterable by window, stakes, table size and opponent mix; multi-series results
	// graph (Net, All-in EV, Showdown blue line, Non-showdown red line); all 10 expanded
	// leak metrics; HU vs 6/9-max positional split; street AF/AFq; biggest pots;
	// individual tournament history; and play-money milestones.
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import {
		ApiError,
		fetchAnalytics,
		fetchAnalyticsLeaks,
		fetchConfig,
		fetchTournamentHistory,
		startSession
	} from '#lib/nl/api.ts';
	import {
		DRILL_PACK_BY_ID,
		formatLeakBaseline,
		formatLeakValue,
		LEAK_FINDER_NOTE,
		LEAK_FINDER_TITLE,
		LEAK_SEVERITY_CLASSES,
		LEAK_SEVERITY_LABELS,
		type LeakFinderResponse
	} from '#lib/nl/coach-studio.ts';
	import ResultsGraph from '#lib/nl/ResultsGraph.svelte';
	import TournamentHistorySection from '#lib/nl/TournamentHistorySection.svelte';
	import { NO_STATS, practiceLine, statLines } from '#lib/nl/stats.ts';
	import {
		ANALYTICS_NOTE,
		ANALYTICS_TITLE,
		analyticsLines,
		BADGES_NOTE,
		BADGES_TITLE,
		NO_POTS,
		potLine,
		POSITIONS_TITLE,
		POTS_TITLE,
		streakLines,
		STREETS_TITLE
	} from '#lib/nl/analytics.ts';
	import {
		defaultAnalyticsFilters,
		evSummaryLines,
		extendedStreetRows,
		hasActiveAnalyticsFilter,
		leakLines,
		LEAKS_NOTE,
		LEAKS_TITLE,
		NO_FILTERED_STATS,
		positionRowsFrom,
		STATS_OPPONENT_LABELS,
		STATS_OPPONENTS,
		STATS_SIZE_LABELS,
		STATS_SIZES,
		STATS_WINDOW_LABELS,
		STATS_WINDOWS,
		type AnalyticsFilters,
		type ExtendedAnalyticsResponse
	} from '#lib/nl/deep-analytics.ts';
	import type { TournamentHistoryResponse } from '#lib/protocol-v2.ts';

	const DEFAULT_STAKES = ['25/50', '50/100', '100/200', '500/1000'];

	let analytics = $state<ExtendedAnalyticsResponse | null>(null);
	let leakReport = $state<LeakFinderResponse | null>(null);
	let tournamentHistory = $state<TournamentHistoryResponse | null>(null);
	let stakesOptions = $state<string[]>(DEFAULT_STAKES);
	let filters = $state<AnalyticsFilters>(defaultAnalyticsFilters());
	let loading = $state(true);
	let error = $state<string | null>(null);
	let requestSeq = 0;

	const filtered = $derived(hasActiveAnalyticsFilter(filters));
	const stats = $derived(analytics ? statLines(analytics.stats) : []);
	const more = $derived(analytics ? analyticsLines(analytics) : []);
	const evLines = $derived(analytics ? evSummaryLines(analytics) : []);
	const leaks = $derived(analytics ? leakLines(analytics) : []);
	const huPositions = $derived(
		analytics?.hu_positions ? positionRowsFrom(analytics.hu_positions, true) : []
	);
	const ringPositions = $derived(
		analytics ? positionRowsFrom(analytics.ring_positions ?? analytics.positions, false) : []
	);
	const huHands = $derived(
		(analytics?.hu_positions ?? []).reduce((sum, row) => sum + row.hands, 0)
	);
	const ringHands = $derived(
		(analytics?.ring_positions ?? analytics?.positions ?? []).reduce(
			(sum, row) => sum + row.hands,
			0
		)
	);
	const showHuTable = $derived(
		huPositions.length > 0 && (filters.size === 'hu' || (filters.size === 'all' && huHands > 0))
	);
	const showRingTable = $derived(
		filters.size !== 'hu' && (ringHands > 0 || filters.size !== 'all' || !showHuTable)
	);
	const streets = $derived(analytics ? extendedStreetRows(analytics) : []);
	const streaks = $derived(analytics ? streakLines(analytics.streaks) : []);
	const pots = $derived(analytics?.biggest_pots ?? []);
	const badges = $derived(analytics?.badges ?? []);
	const practice = $derived(analytics ? practiceLine(analytics.stats) : null);

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';
	const heading = 'mb-4 text-m text-gold text-shadow-ink';
	const when = (at: number) =>
		new Date(at * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
	const toneClass = (tone?: 'gold' | 'blue' | 'red' | 'green' | 'neutral') =>
		tone === 'gold'
			? 'text-gold'
			: tone === 'blue'
				? 'text-blue-light'
				: tone === 'red'
					? 'text-red-light'
					: tone === 'green'
						? 'text-green-light'
						: 'text-paper';

	async function loadAnalytics(snapshot: AnalyticsFilters, withMeta = false) {
		const seq = ++requestSeq;
		loading = true;
		error = null;
		try {
			let data: ExtendedAnalyticsResponse;
			try {
				data = await fetchAnalytics(fetch, snapshot);
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				data = await fetchAnalytics(fetch, snapshot);
			}
			if (seq !== requestSeq) return;
			analytics = data;
			fetchAnalyticsLeaks(fetch, snapshot)
				.then((report) => {
					if (seq === requestSeq) leakReport = report;
				})
				.catch(() => {
					// Leak finder is non-blocking; analytics remain visible.
				});
			if (withMeta) {
				fetchConfig()
					.then((c) => {
						if (c.stakes.length) {
							stakesOptions = c.stakes.map((s) => `${s.small_blind}/${s.big_blind}`);
						}
					})
					.catch(() => {
						// Default stakes options remain available.
					});
				fetchTournamentHistory()
					.then((h) => {
						tournamentHistory = h;
					})
					.catch(() => {
						// Tournament history is non-blocking.
					});
			}
		} catch (e) {
			if (seq === requestSeq) {
				error = e instanceof Error ? e.message : String(e);
			}
		} finally {
			if (seq === requestSeq) loading = false;
		}
	}

	function applyFilters() {
		void loadAnalytics({ ...filters });
	}

	function clearFilters() {
		filters = defaultAnalyticsFilters();
		void loadAnalytics({ ...filters });
	}

	onMount(() => {
		void loadAnalytics({ ...filters }, true);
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
		<h2 class="mb-4 text-l text-gold text-shadow-ink">{ANALYTICS_TITLE}</h2>
		<p>{ANALYTICS_NOTE}{practice ? ` ${practice}` : ''}</p>
		<form
			class="analytics-filters mt-5 grid grid-cols-4 gap-3 lt-600:grid-cols-2"
			aria-label="Filter analytics"
			onsubmit={(e) => {
				e.preventDefault();
				applyFilters();
			}}
		>
			<label class="grid min-w-0 gap-1">
				<span class="text-xs text-paper-shade">Window</span>
				<select
					class="ui-field min-w-0 w-full"
					name="window"
					aria-label="Time window"
					bind:value={filters.window}
					onchange={applyFilters}
				>
					{#each STATS_WINDOWS as w (w)}
						<option value={w}>{STATS_WINDOW_LABELS[w]}</option>
					{/each}
				</select>
			</label>
			<label class="grid min-w-0 gap-1">
				<span class="text-xs text-paper-shade">Stakes</span>
				<select
					class="ui-field min-w-0 w-full"
					name="stakes"
					aria-label="Stakes"
					bind:value={filters.stakes}
					onchange={applyFilters}
				>
					<option value="">All stakes</option>
					{#each stakesOptions as s (s)}
						<option value={s}>{s}</option>
					{/each}
				</select>
			</label>
			<label class="grid min-w-0 gap-1">
				<span class="text-xs text-paper-shade">Table size</span>
				<select
					class="ui-field min-w-0 w-full"
					name="size"
					aria-label="Table size"
					bind:value={filters.size}
					onchange={applyFilters}
				>
					{#each STATS_SIZES as sz (sz)}
						<option value={sz}>{STATS_SIZE_LABELS[sz]}</option>
					{/each}
				</select>
			</label>
			<label class="grid min-w-0 gap-1">
				<span class="text-xs text-paper-shade">Opponents</span>
				<select
					class="ui-field min-w-0 w-full"
					name="opponents"
					aria-label="Opponents"
					bind:value={filters.opponents}
					onchange={applyFilters}
				>
					{#each STATS_OPPONENTS as opp (opp)}
						<option value={opp}>{STATS_OPPONENT_LABELS[opp]}</option>
					{/each}
				</select>
			</label>
		</form>
		{#if filtered}
			<div class="mt-3 flex flex-wrap items-center justify-between gap-3 text-s text-paper-shade">
				<span>Showing filtered hands</span>
				<button type="button" class="ui-btn small" onclick={clearFilters}>Clear filters</button>
			</div>
		{/if}
		{#if error}<p class="error mt-4 text-red-light" role="alert">{error}</p>{/if}
		{#if loading && !error}<p class="mt-4 text-s text-paper-shade" role="status">Loading…</p>{/if}
	</section>

	{#if analytics}
		{#if analytics.stats.hands === 0}
			<section class={panel}>
				<p>{filtered ? NO_FILTERED_STATS : NO_STATS}</p>
				{#if filtered}
					<p class="mt-4">
						<button type="button" class="ui-btn small" onclick={clearFilters}>Clear filters</button>
					</p>
				{/if}
			</section>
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
				<dl
					class="ev-summary mt-4 grid grid-cols-4 gap-4 lt-600:grid-cols-2"
					aria-label="All-in EV and showdown breakdown"
				>
					{#each evLines as line (line.key)}
						<div class="ui-inset grid gap-1 px-4 py-3 text-center" title={line.about}>
							<dt class="text-s text-paper-shade">{line.label}</dt>
							<dd class={['stat-' + line.key, 'text-l', toneClass(line.tone)]}>{line.value}</dd>
						</div>
					{/each}
				</dl>
			</section>

			<ResultsGraph points={analytics.graph} />

			<section class="leaks {panel}" aria-label={LEAKS_TITLE}>
				<h2 class={heading}>{LEAKS_TITLE}</h2>
				<p class="mb-4 text-s text-paper-shade">{LEAKS_NOTE}</p>
				<dl class="grid grid-cols-5 gap-3 lt-600:grid-cols-3 lt-460:grid-cols-2">
					{#each leaks as line (line.key)}
						<div class="ui-inset grid gap-1 px-3 py-3 text-center" title={line.about}>
							<dt class="text-xs text-paper-shade">{line.label}</dt>
							<dd class="leak-{line.key} text-m text-paper">{line.value}</dd>
						</div>
					{/each}
				</dl>
			</section>

			{#if leakReport}
				<section class="leak-finder {panel}" aria-label={LEAK_FINDER_TITLE}>
					<div class="mb-3 flex flex-wrap items-baseline justify-between gap-2">
						<h2 class="text-m text-gold text-shadow-ink">{LEAK_FINDER_TITLE}</h2>
						<span class="text-xs text-paper-shade">
							{leakReport.hands_analyzed.toLocaleString('en-US')} hands analyzed
						</span>
					</div>
					<p class="mb-4 text-s text-paper-shade">{LEAK_FINDER_NOTE}</p>
					{#if !leakReport.sufficient_sample}
						<div class="ui-inset grid gap-3 px-5 py-4 text-s text-mist">
							<p>
								Play at least <strong>{leakReport.min_sample_hands}</strong> competitive wallet
								hands in this filter (currently {leakReport.hands_analyzed}/{leakReport.min_sample_hands})
								to unlock automated statistical leak detection.
							</p>
							<p>
								<a class="ui-btn small blue" href="{resolve('/')}?drill=preflop_open">
									Start preflop opening drill
								</a>
							</p>
						</div>
					{:else if leakReport.leaks.length === 0}
						<div class="ui-inset px-5 py-4 text-s text-green-light" role="status">
							No major statistical leaks detected in this sample — your core frequencies are within
							winning baselines.
						</div>
					{:else}
						<ul class="grid gap-4">
							{#each leakReport.leaks as item (item.id)}
								<li
									class="leak-card ui-inset grid gap-3 px-5 py-4"
									data-leak-id={item.id}
									data-leak-severity={item.severity}
								>
									<div class="flex flex-wrap items-center justify-between gap-2">
										<div class="flex flex-wrap items-center gap-2">
											<h3 class="text-s text-gold-light">{item.title}</h3>
											<span
												class={[
													'rounded-[4px] border px-2 py-0.5 text-xs',
													LEAK_SEVERITY_CLASSES[item.severity]
												]}
											>
												{LEAK_SEVERITY_LABELS[item.severity]}
											</span>
										</div>
										<span class="text-xs text-paper-shade">
											Observed <strong class="text-paper">
												{formatLeakValue(item.observed, item.unit)}
											</strong>
											· Baseline {formatLeakBaseline(
												item.baseline_min,
												item.baseline_max,
												item.unit
											)}
										</span>
									</div>
									<p class="text-s leading-[1.4] text-mist">{item.explanation}</p>
									{#if item.recommended_drills.length}
										<div class="flex flex-wrap items-center gap-2">
											<span class="text-xs text-paper-shade">Recommended drill:</span>
											{#each item.recommended_drills as drillId (drillId)}
												{@const meta = DRILL_PACK_BY_ID[drillId]}
												<a
													class="ui-btn small blue leak-drill-launch"
													data-drill={drillId}
													href="{resolve('/')}?drill={encodeURIComponent(drillId)}"
												>
													Practice: {meta ? meta.title : drillId}
												</a>
											{/each}
										</div>
									{/if}
								</li>
							{/each}
						</ul>
					{/if}
				</section>
			{/if}

			<section class="positions {panel}" aria-label={POSITIONS_TITLE}>
				<h2 class={heading}>{POSITIONS_TITLE}</h2>
				<div class="grid gap-6">
					{#if showHuTable}
						<div data-positions="hu">
							<h3 class="mb-2 text-s text-gold-light">Heads-up (2 seats)</h3>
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
										{#each huPositions as row (row.position)}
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
						</div>
					{/if}
					{#if showRingTable}
						<div data-positions="ring">
							<h3 class="mb-2 text-s text-gold-light">6/9-max (3–9 seats)</h3>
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
										{#each ringPositions as row (row.position)}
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
						</div>
					{/if}
				</div>
			</section>

			<div class="grid grid-cols-2 gap-8 lt-600:grid-cols-1">
				<section class="streets {panel}" aria-label={STREETS_TITLE}>
					<h2 class={heading}>{STREETS_TITLE}</h2>
					<div class="overflow-x-auto">
						<table class="w-full text-left text-s">
							<thead class="text-paper-shade">
								<tr>
									<th scope="col" class="py-2 pr-4 font-[400]">Street</th>
									<th scope="col" class="py-2 pr-4 text-right font-[400]">Seen</th>
									<th scope="col" class="py-2 pr-4 text-right font-[400]" title="Aggression factor">
										AF
									</th>
									<th scope="col" class="py-2 text-right font-[400]" title="Aggression frequency">
										AFq
									</th>
								</tr>
							</thead>
							<tbody class="text-paper">
								{#each streets as row (row.street)}
									<tr class="border-t-2 border-deep-slate">
										<th scope="row" class="py-2 pr-4 font-[400]">{row.name}</th>
										<td class="py-2 pr-4 text-right">{row.seen}</td>
										<td class="py-2 pr-4 text-right">{row.af}</td>
										<td class="py-2 text-right">{row.afq}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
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

		{#if tournamentHistory}
			<TournamentHistorySection history={tournamentHistory} />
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
