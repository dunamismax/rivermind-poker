<script lang="ts">
	// Full live tournament lobby & detail view (P16.1, P16.2):
	// blind schedule preview (with BBA & break markers), starting stack, payout tiers,
	// live chip-count leaderboard across remaining entrants (with PKO bounties and Watch
	// table links), clickable MTT railbird table switcher (`table_ids`), and play-chip
	// register / late-reg / re-entry / add-on controls. Strictly D-1 play money only.
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import {
		addonTournament,
		reenterTournament,
		registerTournament,
		startTournament,
		unregisterTournament
	} from './api.ts';
	import {
		blindsText,
		bountyText,
		buyInChoice,
		canStart,
		clockText,
		durationText,
		hudStatusBadge,
		ordinal,
		structureLabel,
		TOURNAMENT_LEAVE_NOTE,
		type TournamentDetailResponse
	} from './tournament.ts';

	let {
		detail,
		balance = null,
		invite = null,
		onwatch,
		onupdated
	}: {
		detail: TournamentDetailResponse;
		balance?: number | null;
		invite?: string | null;
		/** Optional in-page table switcher callback; when omitted, table buttons link to `/?table=...`. */
		onwatch?: (tableId: string) => void;
		/** Called after register, unregister, start, re-entry or add-on succeeds. */
		onupdated?: () => Promise<void> | void;
	} = $props();

	let now = $state(Date.now() / 1000);
	const timer = setInterval(() => {
		now = Date.now() / 1000;
	}, 1000);
	onDestroy(() => clearInterval(timer));

	let busy = $state<string | null>(null);
	let error = $state('');
	let notice = $state('');
	let scheduleExpanded = $state(false);

	const commas = (n: number) => n.toLocaleString('en-US');
	const info = $derived(detail.tournament);
	const statusBadge = $derived(hudStatusBadge(detail));
	const currentLevel = $derived(info.level);
	const isBba = $derived(detail.ante_mode === 'bba');
	const nextClock = $derived.by(() => {
		if (detail.on_break && detail.break_ends_at !== null) {
			return `Break ends in ${clockText(detail.break_ends_at, now)}`;
		}
		if (info.status === 'running' && info.next !== null && info.next_level_at !== null) {
			return `Next ${blindsText(info.next.small_blind, info.next.big_blind, info.next.ante)}${
				isBba && info.next.ante > 0 ? ' (BBA)' : ''
			} in ${clockText(info.next_level_at, now)}`;
		}
		return null;
	});

	const canRegisterNow = $derived(
		!detail.viewer.registered &&
			!detail.viewer.seated &&
			!detail.viewer.eliminated &&
			(detail.status === 'registering' || detail.late_reg_open)
	);
	const canStartNow = $derived(
		detail.status === 'registering' && detail.viewer.registered && canStart(info)
	);
	const canUnregisterNow = $derived(detail.status === 'registering' && detail.viewer.registered);

	const visibleSchedule = $derived(
		scheduleExpanded ? detail.blind_schedule : detail.blind_schedule.slice(0, 10)
	);

	const badgeTone: Record<'break' | 'h4h' | 'bubble' | 'itm', string> = {
		break: 'border-blue-light bg-blue-deep text-blue-light',
		h4h: 'border-gold bg-amber-deep text-gold-light',
		bubble: 'border-gold bg-amber-deep text-gold-light',
		itm: 'border-green-light bg-green-deep text-green-light'
	};

	function openTable(tableId: string) {
		if (onwatch) {
			onwatch(tableId);
		} else {
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			void goto(`${resolve('/')}?table=${encodeURIComponent(tableId)}`);
		}
	}

	async function run(key: string, task: () => Promise<void>) {
		busy = key;
		error = '';
		notice = '';
		try {
			await task();
			await onupdated?.();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	function handleRegister() {
		void run('register', async () => {
			const res = await registerTournament(detail.id, invite);
			notice = detail.late_reg_open
				? 'Late registration confirmed — opening your table.'
				: 'Registered for this tournament.';
			if (detail.kind === 'sng') {
				openTable(res.table_id);
			} else if (detail.late_reg_open) {
				await onupdated?.();
			}
		});
	}

	function handleUnregister() {
		void run('unregister', async () => {
			await unregisterTournament(detail.id);
			notice = 'Unregistered and refunded your play-chip entry.';
		});
	}

	function handleStart() {
		void run('start', async () => {
			await startTournament(detail.id);
			notice = 'Tournament started!';
		});
	}

	function handleReentry() {
		void run('reentry', async () => {
			const res = await reenterTournament(detail.id);
			notice = 'Re-entry confirmed — taking your new seat.';
			openTable(res.table_id);
		});
	}

	function handleAddon() {
		void run('addon', async () => {
			const res = await addonTournament(detail.id);
			notice = `Added ${commas(res.chips)} tournament chips${res.cost > 0 ? ` (${commas(res.cost)} play chips)` : ''}.`;
		});
	}

	const pill = 'inline-flex items-center rounded-[4px] border px-3 py-0 text-xs whitespace-nowrap';
</script>

<div class="tournament-detail grid min-w-0 gap-6" data-tournament-detail={detail.id}>
	<section
		class="ui-panel grid min-w-0 gap-5 px-7 pt-6 pb-7 lt-600:px-4"
		aria-labelledby="tourney-detail-title"
	>
		<div class="flex flex-wrap items-start justify-between gap-4">
			<div class="grid min-w-0 gap-2">
				<div class="flex flex-wrap items-center gap-2">
					<h2 id="tourney-detail-title" class="text-l text-gold text-shadow-ink">
						{detail.name}
					</h2>
					<span class="{pill} border-slate bg-ink text-paper-shade">
						{detail.kind === 'mtt' ? 'Multi-table' : 'Sit & Go'}
					</span>
					<span class="{pill} border-slate bg-ink text-gold-light">
						{structureLabel(detail.structure)}
					</span>
					{#if isBba}
						<span class="{pill} border-blue-light bg-blue-deep text-blue-light">BBA</span>
					{/if}
					{#if detail.pko}
						<span class="{pill} border-gold bg-amber-deep text-gold-light">PKO</span>
					{/if}
					{#if detail.private}
						<span class="{pill} border-gold bg-gold text-ink">Private</span>
					{/if}
					{#if statusBadge}
						<span
							class="{pill} {badgeTone[statusBadge.kind]}"
							data-tournament-status-badge={statusBadge.kind}
						>
							{statusBadge.label}
						</span>
					{:else if detail.status === 'registering'}
						<span class="{pill} border-green-light bg-green-deep text-green-light">
							Registering
						</span>
					{:else if detail.status === 'finished'}
						<span class="{pill} border-slate bg-ink text-mist">Finished</span>
					{:else if detail.status === 'cancelled'}
						<span class="{pill} border-red-light bg-red-deep text-red-light">Cancelled</span>
					{/if}
				</div>
				{#if nextClock}
					<p class="text-s text-gold-light" aria-live="off">{nextClock}</p>
				{/if}
				<p class="text-xs text-mist">
					Play chips only (D-1): buy-ins, re-entries, add-ons, bounties and prizes are play chips
					and have no cash value.
				</p>
			</div>

			<div class="flex flex-wrap items-center gap-3">
				{#if detail.viewer.table_id && detail.status === 'running'}
					<button
						type="button"
						class="ui-btn small amber open-my-table"
						onclick={() => openTable(detail.viewer.table_id!)}
					>
						Open my table
					</button>
				{:else if detail.table_ids.length > 0}
					<button
						type="button"
						class="ui-btn small watch-first-table"
						onclick={() => openTable(detail.table_ids[0])}
					>
						Watch table
					</button>
				{/if}

				{#if canRegisterNow}
					<button
						type="button"
						class="ui-btn small amber register-btn"
						disabled={busy !== null || (balance !== null && detail.buy_in > balance)}
						onclick={handleRegister}
					>
						{detail.late_reg_open ? 'Late register' : 'Register'} · {buyInChoice(detail.buy_in)}
					</button>
				{/if}
				{#if canStartNow}
					<button
						type="button"
						class="ui-btn small blue start-now"
						disabled={busy !== null}
						onclick={handleStart}
					>
						Start now
					</button>
				{/if}
				{#if canUnregisterNow}
					<button
						type="button"
						class="ui-btn small unregister"
						disabled={busy !== null}
						onclick={handleUnregister}
					>
						Unregister
					</button>
				{/if}
				{#if detail.viewer.can_reentry}
					<button
						type="button"
						class="ui-btn small amber reentry-btn"
						disabled={busy !== null || (balance !== null && detail.buy_in > balance)}
						onclick={handleReentry}
					>
						Re-enter · {buyInChoice(detail.buy_in)}
					</button>
				{/if}
				{#if detail.viewer.can_addon}
					<button
						type="button"
						class="ui-btn small green addon-btn"
						disabled={busy !== null || (balance !== null && detail.addon_cost > balance)}
						onclick={handleAddon}
					>
						Add-on +{commas(detail.addon_chips)} · {buyInChoice(detail.addon_cost)}
					</button>
				{/if}
			</div>
		</div>

		{#if error}
			<p class="error text-s text-red-light" role="alert">{error}</p>
		{/if}
		{#if notice}
			<p class="notice text-s text-green-light" role="status">{notice}</p>
		{/if}

		<!-- Key tournament metrics -->
		<div class="grid grid-cols-3 gap-3 lt-600:grid-cols-2 lt-460:grid-cols-1">
			<div class="ui-inset grid gap-1 px-4 py-3">
				<span class="text-xs text-haze">Starting stack</span>
				<span class="text-m text-paper">{commas(detail.starting_stack)} chips</span>
				<span class="text-xs text-mist">Levels: {durationText(detail.level_seconds)}</span>
			</div>
			<div class="ui-inset grid gap-1 px-4 py-3">
				<span class="text-xs text-haze">Blinds &amp; ante</span>
				<span class="text-m text-paper">
					Level {currentLevel} · {blindsText(info.small_blind, info.big_blind, info.ante)}
				</span>
				<span class="text-xs text-mist">
					{isBba ? 'Big-Blind Ante (BBA)' : 'Classic ante'}
					{#if detail.break_every_levels > 0}
						· {Math.round(detail.break_seconds / 60)}-min break every {detail.break_every_levels}
						levels
					{/if}
				</span>
			</div>
			<div class="ui-inset grid gap-1 px-4 py-3">
				<span class="text-xs text-haze">Buy-in &amp; prize pool</span>
				<span class="text-m text-gold-light">
					{buyInChoice(detail.buy_in)}{info.pool > 0 ? ` · Pool ${commas(info.pool)}` : ''}
				</span>
				<span class="text-xs text-mist">
					{#if detail.pko}
						Starting bounty {commas(detail.starting_bounty)} play chips (50/50 PKO)
					{:else if detail.paid_places > 0}
						Pays top {detail.paid_places} {detail.paid_places === 1 ? 'place' : 'places'}
					{:else}
						Plays for places
					{/if}
				</span>
			</div>
			<div class="ui-inset grid gap-1 px-4 py-3">
				<span class="text-xs text-haze">Remaining field</span>
				<span class="text-m text-paper">
					{detail.remaining_count} / {info.entrants}
					{#if detail.kind === 'mtt' && detail.tables.length > 0}
						· {detail.tables.length} {detail.tables.length === 1 ? 'table' : 'tables'}
					{/if}
				</span>
				<span class="text-xs text-mist">
					{#if detail.late_reg_open}
						Late reg open through Level {detail.late_reg_levels}
					{:else if detail.late_reg_levels > 0}
						Late reg closed
					{:else}
						No late registration
					{/if}
				</span>
			</div>
			<div class="ui-inset grid gap-1 px-4 py-3">
				<span class="text-xs text-haze">Average stack</span>
				<span class="text-m text-paper">
					{commas(detail.average_stack)} chips
				</span>
				<span class="text-xs text-mist">{detail.average_stack_bb} BB</span>
			</div>
			<div class="ui-inset grid gap-1 px-4 py-3">
				<span class="text-xs text-haze">Your standing</span>
				<span class="text-m text-gold-light">
					{#if detail.viewer.rank !== null}
						Rank {detail.viewer.rank} / {detail.remaining_count}
					{:else if detail.viewer.place !== null}
						Finished {ordinal(detail.viewer.place)}
					{:else if detail.viewer.registered}
						Registered
					{:else}
						Railbirding
					{/if}
				</span>
				<span class="text-xs text-mist">
					{#if detail.viewer.chips !== null}
						{commas(detail.viewer.chips)} chips
						{#if detail.pko && detail.viewer.bounty !== null}
							· {bountyText(detail.viewer.bounty)}
						{/if}
					{:else if detail.pko && detail.viewer.bounties_won > 0}
						Bounties won: {commas(detail.viewer.bounties_won)}
					{:else}
						{detail.reentry_allowed
							? `Re-entries: ${detail.viewer.reentries_used}/${detail.max_reentries}`
							: 'Freezeout'}
					{/if}
				</span>
			</div>
		</div>

		<!-- Active tournament mode flags -->
		<div class="flex flex-wrap gap-2 text-xs text-mist">
			{#if detail.late_reg_levels > 0}
				<span class="ui-inset px-3 py-1">
					Late reg: Levels 1–{detail.late_reg_levels} ({detail.late_reg_open ? 'open' : 'closed'})
				</span>
			{/if}
			{#if detail.reentry_allowed}
				<span class="ui-inset px-3 py-1">
					Re-entry allowed (max {detail.max_reentries})
				</span>
			{/if}
			{#if detail.addon_allowed}
				<span class="ui-inset px-3 py-1">
					Add-on: +{commas(detail.addon_chips)} chips ({buyInChoice(detail.addon_cost)})
				</span>
			{/if}
			{#if detail.viewer.seated && detail.status === 'running'}
				<span class="text-haze">{TOURNAMENT_LEAVE_NOTE}</span>
			{/if}
		</div>
	</section>

	<!-- MTT Railbird Table Switcher (`table_ids`) -->
	{#if detail.tables.length > 0}
		<section
			class="ui-panel grid min-w-0 gap-4 px-7 pt-6 pb-7 lt-600:px-4"
			aria-labelledby="tourney-tables-title"
			data-railbird-switcher
		>
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<h3 id="tourney-tables-title" class="text-m text-gold text-shadow-ink">
					{detail.kind === 'mtt' ? 'Tables · Railbird Switcher' : 'Table'} ({detail.table_ids
						.length})
				</h3>
				<span class="text-xs text-mist">Jump to any active table to railbird or play.</span>
			</div>
			<ul class="grid grid-cols-2 gap-3 lt-600:grid-cols-1">
				{#each detail.tables as tbl (tbl.table_id)}
					{@const isYours = detail.viewer.table_id === tbl.table_id}
					<li
						class={[
							'ui-inset flex flex-wrap items-center justify-between gap-3 px-4 py-3',
							isYours && 'border-gold'
						]}
						data-railbird-table={tbl.table_id}
					>
						<div class="grid min-w-0 gap-1">
							<div class="flex flex-wrap items-center gap-2">
								<span class="truncate text-paper">{tbl.name}</span>
								{#if isYours}
									<span class="{pill} border-gold bg-amber-deep text-gold-light">Your table</span>
								{/if}
								{#if tbl.hand_in_progress}
									<span class="{pill} border-green-light bg-green-deep text-green-light">
										In hand
									</span>
								{/if}
							</div>
							<span class="text-xs text-mist">
								{tbl.players}
								{tbl.players === 1 ? 'player' : 'players'} · Avg {commas(tbl.avg_stack)}
								· Min {commas(tbl.min_stack)} · Max {commas(tbl.max_stack)}
							</span>
						</div>
						{#if onwatch}
							<button
								type="button"
								class={['ui-btn small', isYours ? 'amber' : 'blue']}
								onclick={() => openTable(tbl.table_id)}
							>
								{isYours ? 'Go to table' : 'Watch table'}
							</button>
						{:else}
							<a
								class={['ui-btn small no-underline', isYours ? 'amber' : 'blue']}
								href="{resolve('/')}?table={encodeURIComponent(tbl.table_id)}"
							>
								{isYours ? 'Go to table' : 'Watch table'}
							</a>
						{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	<!-- Live Chip-Count Leaderboard across all remaining entrants -->
	<section
		class="ui-panel grid min-w-0 gap-4 px-7 pt-6 pb-7 lt-600:px-4"
		aria-labelledby="tourney-leaderboard-title"
		data-tournament-leaderboard
	>
		<div class="flex flex-wrap items-baseline justify-between gap-2">
			<h3 id="tourney-leaderboard-title" class="text-m text-gold text-shadow-ink">
				Chip standings ({detail.leaderboard.length})
			</h3>
			<span class="text-xs text-mist">
				Avg {commas(detail.average_stack)} ({detail.average_stack_bb} BB)
			</span>
		</div>
		{#if detail.leaderboard.length === 0}
			<p class="text-s text-haze">No active stacks right now.</p>
		{:else}
			<div class="overflow-x-auto">
				<table class="w-full min-w-[320px] border-collapse text-left text-s">
					<thead>
						<tr class="border-b-2 border-deep-slate text-xs text-haze">
							<th class="py-2 pr-3">#</th>
							<th class="py-2 pr-3">Player</th>
							<th class="py-2 pr-3 text-right">Chips</th>
							<th class="py-2 pr-3 text-right">BB</th>
							{#if detail.pko}
								<th class="py-2 pr-3 text-right">Bounty</th>
							{/if}
							<th class="py-2 text-right">Table</th>
						</tr>
					</thead>
					<tbody>
						{#each detail.leaderboard as row (row.ref + '-' + row.rank)}
							<tr
								class={[
									'border-b border-deep-slate',
									row.you ? 'bg-amber-deep text-gold-light' : 'text-paper-shade'
								]}
								data-leaderboard-row={row.rank}
							>
								<td class="py-2 pr-3 text-mist">{row.rank}</td>
								<td class="py-2 pr-3">
									<span class="inline-flex flex-wrap items-center gap-2">
										<span>{row.name}{row.you ? ' (you)' : ''}</span>
										{#if row.bot}
											<span class="rounded-[4px] bg-ink px-2 text-xs text-violet-light">Bot</span>
										{/if}
									</span>
								</td>
								<td class="py-2 pr-3 text-right text-paper">{commas(row.chips)}</td>
								<td class="py-2 pr-3 text-right text-mist">{row.chips_bb.toFixed(1)}</td>
								{#if detail.pko}
									<td class="py-2 pr-3 text-right whitespace-nowrap text-gold-light">
										{#if row.bounty !== null && row.bounty > 0}
											{bountyText(row.bounty)}
										{:else}
											—
										{/if}
										{#if row.bounties_won > 0}
											<span class="ml-1 text-xs text-green-light">
												(+{commas(row.bounties_won)})
											</span>
										{/if}
									</td>
								{/if}
								<td class="py-2 text-right whitespace-nowrap">
									{#if row.table_id}
										{#if onwatch}
											<button
												type="button"
												class="ui-btn small"
												onclick={() => openTable(row.table_id!)}
											>
												Watch table
											</button>
										{:else}
											<a
												class="ui-btn small no-underline"
												href="{resolve('/')}?table={encodeURIComponent(row.table_id)}"
											>
												Watch table
											</a>
										{/if}
									{:else}
										<span class="text-xs text-haze">—</span>
									{/if}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	</section>

	<!-- Eliminated / Final Standings -->
	{#if detail.places.length > 0}
		<section
			class="ui-panel grid min-w-0 gap-4 px-7 pt-6 pb-7 lt-600:px-4"
			aria-labelledby="tourney-places-title"
		>
			<h3 id="tourney-places-title" class="text-m text-gold text-shadow-ink">
				Finishes ({detail.places.length})
			</h3>
			<ol class="grid gap-2 text-s">
				{#each detail.places as place (place.place)}
					<li
						class={[
							'ui-inset flex flex-wrap items-center justify-between gap-3 px-4 py-2',
							place.you ? 'text-gold-light' : 'text-paper-shade'
						]}
					>
						<span>
							{ordinal(place.place)} · {place.name}{place.you ? ' (you)' : ''}
							{#if place.bot}
								<span class="ml-2 rounded-[4px] bg-ink px-2 text-xs text-violet-light">Bot</span>
							{/if}
						</span>
						<span class="text-xs text-mist">
							{#if place.prize > 0}
								<span class="text-green-light">{commas(place.prize)} play chips</span>
							{:else}
								Out of the money
							{/if}
							{#if detail.pko && place.bounties_won > 0}
								· Bounties +{commas(place.bounties_won)}
							{/if}
						</span>
					</li>
				{/each}
			</ol>
		</section>
	{/if}

	<!-- Payout Tiers & Blind Schedule side-by-side on wide screens -->
	<div class="grid grid-cols-[minmax(0,1fr)_minmax(0,2fr)] gap-6 lt-600:grid-cols-1">
		<section
			class="ui-panel grid min-w-0 content-start gap-4 px-7 pt-6 pb-7 lt-600:px-4"
			aria-labelledby="tourney-payouts-title"
			data-payout-tiers
		>
			<h3 id="tourney-payouts-title" class="text-m text-gold text-shadow-ink">Payout tiers</h3>
			{#if detail.buy_in === 0}
				<p class="text-s text-mist">Free entry · plays for places, not chips.</p>
			{:else if detail.payout_tiers.length === 0}
				<p class="text-s text-haze">Payouts are set when play begins.</p>
			{:else}
				<ol class="grid gap-2 text-s">
					{#each detail.payout_tiers as tier (tier.place)}
						<li class="ui-inset flex flex-wrap items-center justify-between gap-3 px-4 py-2">
							<span class="text-paper">{ordinal(tier.place)}</span>
							<span class="text-xs text-mist">{tier.percent}%</span>
							<span class="text-gold-light">{commas(tier.prize)} chips</span>
						</li>
					{/each}
				</ol>
			{/if}
		</section>

		<section
			class="ui-panel grid min-w-0 content-start gap-4 px-7 pt-6 pb-7 lt-600:px-4"
			aria-labelledby="tourney-schedule-title"
			data-blind-schedule
		>
			<div class="flex flex-wrap items-center justify-between gap-2">
				<h3 id="tourney-schedule-title" class="text-m text-gold text-shadow-ink">
					Blind schedule ({detail.blind_schedule.length} levels)
				</h3>
				{#if detail.blind_schedule.length > 10}
					<button
						type="button"
						class="ui-btn small"
						onclick={() => (scheduleExpanded = !scheduleExpanded)}
					>
						{scheduleExpanded ? 'Show fewer' : `Show all ${detail.blind_schedule.length}`}
					</button>
				{/if}
			</div>
			<div class="overflow-x-auto">
				<table class="w-full min-w-[280px] border-collapse text-left text-s">
					<thead>
						<tr class="border-b-2 border-deep-slate text-xs text-haze">
							<th class="py-2 pr-3">Level</th>
							<th class="py-2 pr-3">Blinds</th>
							<th class="py-2 pr-3">Ante</th>
							<th class="py-2 text-right">Duration</th>
						</tr>
					</thead>
					<tbody>
						{#each visibleSchedule as lvl (lvl.level)}
							{@const isCurrent = detail.status === 'running' && lvl.level === currentLevel}
							<tr
								class={[
									'border-b border-deep-slate',
									isCurrent ? 'bg-amber-deep text-gold-light' : 'text-paper-shade'
								]}
								data-schedule-level={lvl.level}
							>
								<td class="py-2 pr-3 whitespace-nowrap">
									{lvl.level}{#if isCurrent}<span class="ml-2 text-xs text-gold">Now</span>{/if}
								</td>
								<td class="py-2 pr-3 whitespace-nowrap text-paper">
									{commas(lvl.small_blind)}/{commas(lvl.big_blind)}
								</td>
								<td class="py-2 pr-3 whitespace-nowrap text-mist">
									{#if lvl.ante > 0}
										{commas(lvl.ante)}{lvl.ante_mode === 'bba' ? ' BBA' : ''}
									{:else}
										—
									{/if}
								</td>
								<td class="py-2 text-right whitespace-nowrap text-mist">
									{durationText(lvl.duration_seconds)}
								</td>
							</tr>
							{#if lvl.is_break_after}
								<tr class="border-b border-deep-slate bg-blue-deep text-xs text-blue-light">
									<td colspan="4" class="px-3 py-1">
										{Math.round(detail.break_seconds / 60)}-minute synchronized break after Level
										{lvl.level}
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
			</div>
		</section>
	</div>
</div>
