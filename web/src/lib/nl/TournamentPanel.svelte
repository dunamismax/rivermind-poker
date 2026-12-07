<script lang="ts">
	// A tournament's level, clock, prizes, places, live re-entry/add-on and quick MTT table
	// switcher at its table (P11.6, P16.1, P16.2), opened from the table's bar.
	// The clock runs on the server's time, offset by when the view was made.
	import { onDestroy } from 'svelte';
	import { resolve } from '$app/paths';
	import type { TournamentInfo } from '../protocol-v2.ts';
	import {
		addonTournament,
		reenterTournament,
		startTournament,
		unregisterTournament
	} from './api.ts';
	import {
		bountyText,
		buyInChoice,
		canStart,
		clockText,
		hudStatusBadge,
		nextLevelLine,
		placeLine,
		prizeLine,
		statusLine,
		structureLabel,
		TOURNAMENT_LEAVE_NOTE,
		yourResult,
		type TournamentDetailResponse
	} from './tournament.ts';

	let {
		info,
		tableId,
		tournamentId,
		detail = null,
		serverTime,
		seated,
		onclose,
		onleft,
		onwatch,
		onrefresh
	}: {
		info: TournamentInfo;
		tableId: string;
		/** Parent tournament ID (`mtt_...` for MTTs, or `tableId` for SNGs). */
		tournamentId?: string;
		/** Live detail from `GET /api/tournaments/:id` when available (P16.1, P16.2). */
		detail?: TournamentDetailResponse | null;
		/** The view's `server_time`. */
		serverTime: number;
		seated: boolean;
		onclose: () => void;
		/** After unregistering: the player has no seat here any more. */
		onleft: () => void;
		/** Switch the viewer to another MTT table (railbirding or after re-entry). */
		onwatch?: (targetTableId: string) => void;
		/** Refresh balance and tournament detail after an in-tournament action. */
		onrefresh?: () => void;
	} = $props();

	let offset = $derived(serverTime - Date.now() / 1000);
	let now = $state(Date.now() / 1000);
	const timer = setInterval(() => (now = Date.now() / 1000), 1000);
	onDestroy(() => clearInterval(timer));

	let busy = $state(false);
	let error = $state('');
	let notice = $state('');

	async function act(task: () => Promise<void>): Promise<void> {
		busy = true;
		error = '';
		notice = '';
		try {
			await task();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	const commas = (n: number) => n.toLocaleString('en-US');
	const resolvedId = $derived(tournamentId ?? tableId);
	const next = $derived(nextLevelLine(info, now + offset));
	const result = $derived(yourResult(info));
	const startable = $derived(canStart(info));
	const badge = $derived(hudStatusBadge(detail));
	const breakLeft = $derived(
		detail?.on_break && detail.break_ends_at !== null
			? clockText(detail.break_ends_at, now + offset)
			: null
	);
	const badgeClass: Record<'break' | 'h4h' | 'bubble' | 'itm', string> = {
		break: 'border-blue-light bg-blue-deep text-blue-light',
		h4h: 'border-gold bg-amber-deep text-gold-light',
		bubble: 'border-gold bg-amber-deep text-gold-light',
		itm: 'border-green-light bg-green-deep text-green-light'
	};
</script>

<div class="flex flex-wrap items-center justify-between gap-3">
	<div class="flex flex-wrap items-center gap-2">
		<h2 class="text-m text-gold text-shadow-ink">
			{info.kind === 'mtt' ? 'Multi-table tournament' : 'Sit & Go'}
		</h2>
		{#if detail}
			<span class="rounded-[4px] bg-ink px-2 text-xs text-gold-light">
				{structureLabel(detail.structure)}
			</span>
			{#if detail.ante_mode === 'bba'}
				<span
					class="rounded-[4px] border border-blue-light bg-blue-deep px-2 text-xs text-blue-light"
				>
					BBA
				</span>
			{/if}
			{#if detail.pko}
				<span class="rounded-[4px] border border-gold bg-amber-deep px-2 text-xs text-gold-light">
					PKO
				</span>
			{/if}
			{#if badge}
				<span class="rounded-[4px] border px-2 text-xs {badgeClass[badge.kind]}">
					{badge.label}
				</span>
			{/if}
		{/if}
	</div>
	<div class="flex flex-wrap items-center gap-2">
		<a
			class="ui-btn small blue open-lobby-link no-underline"
			href={resolve('/tournaments/[id]', { id: resolvedId })}
		>
			Full lobby
		</a>
		<button type="button" class="ui-btn small" onclick={onclose}>Close</button>
	</div>
</div>

<p class="status text-paper-shade">{statusLine(info)}</p>
{#if breakLeft}
	<p class="text-s text-blue-light" aria-live="off">Synchronized break · resumes in {breakLeft}</p>
{:else if next}
	<p class="next-level text-s text-gold-light" aria-live="off">{next}</p>
{/if}
<p class="prize text-s text-mist">{prizeLine(info)}</p>

{#if detail}
	<div class="grid grid-cols-2 gap-2 text-xs text-mist lt-460:grid-cols-1">
		<div class="ui-inset px-3 py-2">
			<span class="text-haze">Avg stack:</span>
			<span class="ml-1 text-paper">
				{commas(detail.average_stack)} ({detail.average_stack_bb} BB)
			</span>
		</div>
		<div class="ui-inset px-3 py-2">
			<span class="text-haze">Your rank:</span>
			<span class="ml-1 text-gold-light">
				{detail.viewer.rank !== null
					? `${detail.viewer.rank} / ${detail.remaining_count}`
					: detail.viewer.eliminated
						? 'Eliminated'
						: 'Watching'}
			</span>
			{#if detail.pko && detail.viewer.bounty !== null && detail.viewer.bounty > 0}
				<span class="ml-2 text-gold-light">· {bountyText(detail.viewer.bounty)}</span>
			{/if}
		</div>
	</div>
	{#if detail.late_reg_open}
		<p class="text-xs text-green-light">
			Late registration open through Level {detail.late_reg_levels}.
		</p>
	{/if}
{/if}

{#if result}<p class="result text-gold" role="status">{result}</p>{/if}

{#if detail?.viewer.can_reentry || detail?.viewer.can_addon}
	<div class="flex flex-wrap gap-3">
		{#if detail.viewer.can_reentry}
			<button
				type="button"
				class="ui-btn small amber reentry-btn"
				disabled={busy}
				onclick={() =>
					act(async () => {
						const res = await reenterTournament(resolvedId);
						notice = 'Re-entry confirmed — taking your new seat.';
						onrefresh?.();
						onwatch?.(res.table_id);
					})}
			>
				Re-enter · {buyInChoice(detail.buy_in)}
			</button>
		{/if}
		{#if detail.viewer.can_addon}
			<button
				type="button"
				class="ui-btn small green addon-btn"
				disabled={busy}
				onclick={() =>
					act(async () => {
						const res = await addonTournament(resolvedId);
						notice = `Added ${commas(res.chips)} tournament chips.`;
						onrefresh?.();
					})}
			>
				Add-on +{commas(detail.addon_chips)} · {buyInChoice(detail.addon_cost)}
			</button>
		{/if}
	</div>
{/if}

{#if detail && detail.tables.length > 1 && onwatch}
	<div class="grid gap-2 border-t-2 border-deep-slate pt-2" data-popover-railbird>
		<p class="text-xs text-gold-light">Switch MTT table ({detail.tables.length})</p>
		<div class="flex flex-wrap gap-2">
			{#each detail.tables as tbl (tbl.table_id)}
				{@const here = tbl.table_id === tableId}
				<button
					type="button"
					class={['ui-btn small', here ? 'amber' : '']}
					disabled={here}
					onclick={() => onwatch(tbl.table_id)}
				>
					{tbl.name} ({tbl.players}){here ? ' · Here' : ''}
				</button>
			{/each}
		</div>
	</div>
{/if}

{#if info.places.length}
	<ol class="places grid gap-1 text-s text-mist">
		{#each info.places as place (place.place)}
			<li class={place.you ? 'text-gold-light' : ''}>{placeLine(place)}</li>
		{/each}
	</ol>
{/if}
{#if info.status === 'registering' && seated}
	<div class="flex flex-wrap gap-3">
		{#if startable}
			<button
				type="button"
				class="ui-btn small blue start-now"
				disabled={busy}
				onclick={() => act(() => startTournament(tableId))}
			>
				Start now
			</button>
		{/if}
		<button
			type="button"
			class="ui-btn small unregister"
			disabled={busy}
			onclick={() =>
				act(async () => {
					await unregisterTournament(tableId);
					onleft();
				})}
		>
			Unregister
		</button>
	</div>
{:else if info.status === 'running' && seated}
	<p class="text-s text-haze">{TOURNAMENT_LEAVE_NOTE}</p>
{/if}
{#if notice}<p class="text-s text-green-light" role="status">{notice}</p>{/if}
{#if error}<p class="error text-red-light" role="alert">{error}</p>{/if}
