<script lang="ts">
	// Free play-chip reloads in the lobby (P11.2): the daily bonus, and a reload when
	// the player has run out. Play money only (D-1): nothing here is ever bought.
	import type { ReloadKind, WalletResponse } from '../protocol-v2.ts';
	import { claimReload, fetchWallet } from './api.ts';
	import type { NlConnection } from './connection.svelte.ts';
	import { RELOAD_HINT, reloadButton, reloadWait } from './reload.ts';

	let { connection }: { connection: NlConnection } = $props();

	let wallet = $state<WalletResponse | null>(null);
	let claiming = $state<ReloadKind | null>(null);
	let error = $state('');
	let now = $state(Date.now() / 1000);

	// Read the offers again whenever the balance changes, as after leaving a table.
	$effect(() => {
		if (connection.balance === null) return;
		if (wallet !== null && wallet.balance === connection.balance) return;
		let stale = false;
		fetchWallet()
			.then((read) => {
				if (stale) return;
				wallet = read;
				now = Date.now() / 1000;
			})
			.catch(() => {
				// The offers show again on the next read.
			});
		return () => {
			stale = true;
		};
	});

	const offers = $derived(wallet?.reloads ?? []);
	const available = $derived(offers.filter((o) => o.available));
	const waits = $derived(
		offers.map((o) => reloadWait(o, now)).filter((line): line is string => line !== null)
	);

	async function claim(kind: ReloadKind): Promise<void> {
		claiming = kind;
		error = '';
		try {
			wallet = await claimReload(kind);
			now = Date.now() / 1000;
			connection.balance = wallet.balance;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			claiming = null;
		}
	}
</script>

{#if wallet}
	<section class="reloads grid gap-2" aria-label="Free play chips">
		{#if available.length}
			<div class="flex flex-wrap gap-3">
				{#each available as offer (offer.kind)}
					<button
						class="ui-btn small"
						type="button"
						disabled={claiming !== null}
						onclick={() => claim(offer.kind)}
					>
						{reloadButton(offer)}
					</button>
				{/each}
			</div>
		{/if}
		{#each waits as line (line)}<p class="text-s text-haze">{line}</p>{/each}
		<p class="text-s text-haze">{RELOAD_HINT}</p>
		{#if error}<p class="error text-red-light" role="alert">{error}</p>{/if}
	</section>
{/if}
