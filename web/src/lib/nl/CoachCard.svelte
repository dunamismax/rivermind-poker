<script lang="ts">
	// Displays strategy coaching for a single decision (P8.6, P10.6):
	// basic-strategy principles, pot odds / equity, optional verdict on the
	// player's chosen action, and "What RiverMind Hard plays here" with honest
	// D-7 framing and a link to the champion's published evaluation.
	//
	// Uses discrete 10-segment bars instead of inline `style="width: ..."` so the
	// strict site CSP (`style-src 'self'`) is never violated.
	import { resolve } from '$app/paths';
	import type { CoachAdvice, CoachRating } from '../protocol-v2.ts';
	import { COACH_BOT_HEADING, COACH_DISCLAIMER, RATING_LABELS, formatProb } from './coach.ts';
	import { REPOSITORY } from './content.ts';

	let { advice, compact = false }: { advice: CoachAdvice; compact?: boolean } = $props();

	const SEGMENTS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] as const;
	const litCount = (prob: number) => Math.max(prob > 0 ? 1 : 0, Math.round(prob * 10));

	const verdictClass = (rating: CoachRating) =>
		rating === 'solid'
			? 'bg-green-dark text-green-light border-green-light'
			: rating === 'mixed'
				? 'bg-ink text-gold-light border-gold'
				: 'bg-ink text-red-light border-red-light';

	const validReport = (path: string | null) =>
		path && path.startsWith('docs/') && !path.includes('..') ? path : null;
</script>

<div class={['coach-card grid gap-3 text-s text-mist', compact && 'gap-2']}>
	<div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-paper-shade">
		<span class="tag bg-ink px-2 text-gold-light">{advice.position}</span>
		<span class="tag bg-ink px-2 text-paper">{advice.hand_label}</span>
		<span>{advice.effective_bb} bb eff.</span>
		{#if advice.pot_odds_pct !== null}
			<span>Pot odds {advice.pot_odds_pct}%</span>
		{/if}
		{#if advice.equity_pct !== null}
			<span>Strength {advice.equity_pct}%</span>
		{/if}
	</div>

	{#if advice.verdict}
		<div class={['rounded border px-3 py-2', verdictClass(advice.verdict.rating)]} role="status">
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<strong>{RATING_LABELS[advice.verdict.rating]}</strong>
				<span>You played: {advice.verdict.label}</span>
			</div>
			<p class="mt-1 text-mist">{advice.verdict.summary}</p>
		</div>
	{/if}

	{#if advice.principles.length}
		<ul class="grid list-disc gap-1 pl-5 leading-[1.4] text-paper">
			{#each advice.principles as line, i (i)}
				<li>{line}</li>
			{/each}
		</ul>
	{/if}

	{#if advice.bot}
		{@const bot = advice.bot}
		{@const report = validReport(bot.report)}
		<div class="ui-inset grid gap-2 px-3 py-3">
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<h4 class="text-gold-light text-shadow-ink">{COACH_BOT_HEADING}</h4>
				<span class="text-paper-shade">{bot.champion} ({bot.depth_used} bb)</span>
			</div>
			{#if bot.approximate}
				<p class="text-gold">
					Approximate: {bot.notes.join(' ')}
				</p>
			{:else if bot.notes.length}
				<p class="text-paper-shade">{bot.notes.join(' ')}</p>
			{/if}

			{#if bot.actions.length}
				<ul class="grid gap-1.5" aria-label="Bot action probabilities">
					{#each bot.actions as item (`${item.action}:${item.amount ?? ''}`)}
						{@const lit = litCount(item.probability)}
						<li class="grid grid-cols-[minmax(0,1fr)_84px_42px] items-center gap-2">
							<span class="truncate text-paper">{item.label}</span>
							<span class="grid grid-cols-10 gap-[2px]" aria-hidden="true">
								{#each SEGMENTS as seg (seg)}
									<span class={['h-3 rounded-[2px]', seg < lit ? 'bg-gold' : 'bg-deep-slate']}
									></span>
								{/each}
							</span>
							<span class="text-right text-gold-light">{formatProb(item.probability)}</span>
						</li>
					{/each}
				</ul>
			{:else if bot.unavailable_reason}
				<p class="text-paper-shade">{bot.unavailable_reason}</p>
			{/if}

			<p class="text-haze">
				{COACH_DISCLAIMER}
				<a class="text-gold-light underline" href={resolve('/bots')}>About the bots</a>{#if report}
					·
					<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
					<a
						class="text-gold-light underline"
						href="{REPOSITORY}/{report}"
						rel="noreferrer external"
					>
						Published evaluation
					</a>{/if}
			</p>
		</div>
	{:else}
		<p class="text-haze">{COACH_DISCLAIMER}</p>
	{/if}
</div>
