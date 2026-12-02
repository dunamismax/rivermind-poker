<script lang="ts">
	// A hand's deal, checked in the browser (P7.9): the commitment the table showed,
	// and a check, with Web Crypto and nothing else, that the 52 sealed places make it,
	// that every card the viewer saw is the one sealed at its place, and whether this
	// browser saw the same commitment when the hand was dealt. src/lib/deal.ts has the
	// scheme; /fairness says how to check it without this page.
	import { resolve } from '$app/paths';
	import { checkDeal, seenDeal, shownCards, type DealCheck } from '../deal.ts';
	import type { DealProof, HandDetail } from '../protocol-v2.ts';

	let { detail }: { detail: HandDetail } = $props();

	const proof = $derived(detail.deal as DealProof);
	let checked = $state<{ hand: string; result: DealCheck; seen: string | null } | null>(null);
	let busy = $state(false);
	const result = $derived(checked?.hand === detail.hand.hand_id ? checked : null);

	async function check() {
		busy = true;
		try {
			const hand = detail.hand.hand_id;
			const outcome = await checkDeal(proof, shownCards(detail));
			checked = {
				hand,
				result: outcome,
				seen: seenDeal(detail.hand.table_id, detail.hand.hand_no)
			};
		} finally {
			busy = false;
		}
	}

	function download() {
		const body = JSON.stringify({ hand_id: detail.hand.hand_id, ...proof }, null, 2);
		const url = URL.createObjectURL(new Blob([body], { type: 'application/json' }));
		const link = document.createElement('a');
		link.href = url;
		link.download = `rivermind-deal-${detail.hand.hand_id}.json`;
		link.click();
		setTimeout(() => URL.revokeObjectURL(url), 1_000);
	}
</script>

<section class="deal-check ui-inset mt-4 grid gap-3 p-5 text-s" aria-label="The deal's check">
	<p class="text-paper">
		Deal commitment, shown at the table while the hand was played:
		<code class="commitment block font-mono wrap-anywhere text-green-light">
			{proof.commitment}
		</code>
	</p>
	<div class="flex flex-wrap items-center gap-3">
		<button type="button" class="ui-btn small" onclick={check} disabled={busy}>
			Check the deal
		</button>
		<button type="button" class="ui-btn small" onclick={download}>Download the proof</button>
		<a class="text-gold-light" href={resolve('/fairness')}>How it works</a>
	</div>
	{#if result}
		<ul class="result grid gap-1" role="status">
			<li class={result.result.commitment ? 'text-green-light' : 'text-red-light'}>
				{result.result.commitment
					? 'The 52 sealed places make this commitment.'
					: 'The sealed places do not make this commitment.'}
			</li>
			<li
				class={result.result.mismatched.length || result.result.unproved.length
					? 'text-red-light'
					: 'text-green-light'}
			>
				{#if result.result.mismatched.length || result.result.unproved.length}
					{result.result.mismatched.length + result.result.unproved.length} of the cards you saw do not
					match their sealed places.
				{:else}
					All {result.result.matched.length} cards you saw match their sealed places.
				{/if}
			</li>
			<li
				class={result.seen === null || result.seen === proof.commitment
					? 'text-paper'
					: 'text-red-light'}
			>
				{#if result.seen === null}
					This browser did not see this hand dealt, so compare the commitment with one you kept.
				{:else if result.seen === proof.commitment}
					This browser saw the same commitment when the hand was dealt.
				{:else}
					This browser saw a different commitment when the hand was dealt.
				{/if}
			</li>
		</ul>
	{/if}
</section>
