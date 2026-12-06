<script lang="ts">
	// A tournament's level, clock, prizes and places at its table (P11.6), opened from the
	// table's bar. The clock runs on the server's time, offset by when the view was made.
	import { onDestroy } from 'svelte';
	import type { TournamentInfo } from '../protocol-v2.ts';
	import { startTournament, unregisterTournament } from './api.ts';
	import {
		canStart,
		nextLevelLine,
		placeLine,
		prizeLine,
		statusLine,
		TOURNAMENT_LEAVE_NOTE,
		yourResult
	} from './tournament.ts';

	let {
		info,
		tableId,
		serverTime,
		seated,
		onclose,
		onleft
	}: {
		info: TournamentInfo;
		tableId: string;
		/** The view's `server_time`. */
		serverTime: number;
		seated: boolean;
		onclose: () => void;
		/** After unregistering: the player has no seat here any more. */
		onleft: () => void;
	} = $props();

	let offset = $derived(serverTime - Date.now() / 1000);
	let now = $state(Date.now() / 1000);
	const timer = setInterval(() => (now = Date.now() / 1000), 1000);
	onDestroy(() => clearInterval(timer));

	let busy = $state(false);
	let error = $state('');

	async function act(task: () => Promise<void>): Promise<void> {
		busy = true;
		error = '';
		try {
			await task();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	const next = $derived(nextLevelLine(info, now + offset));
	const result = $derived(yourResult(info));
	const startable = $derived(canStart(info));
</script>

<div class="flex items-center justify-between gap-4">
	<h2 class="text-m text-gold text-shadow-ink">
		{info.kind === 'mtt' ? 'Multi-table tournament' : 'Sit & Go'}
	</h2>
	<button type="button" class="ui-btn small" onclick={onclose}>Close</button>
</div>
<p class="status text-paper-shade">{statusLine(info)}</p>
{#if next}<p class="next-level text-s text-gold-light" aria-live="off">{next}</p>{/if}
<p class="prize text-s text-mist">{prizeLine(info)}</p>
{#if result}<p class="result text-gold" role="status">{result}</p>{/if}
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
{#if error}<p class="error text-red-light" role="alert">{error}</p>{/if}
