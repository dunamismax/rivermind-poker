<script lang="ts">
	// Displays strategy coaching for a single decision (P8.6, P10.6, P15.3):
	// basic-strategy principles, pot odds / equity, sizing-aware verdict with
	// EV-loss in BB, exact postflop `feltprep-engine` solver breakdown & interactive
	// 13x13 range heatmap (practice/replay ONLY), and "What RiverMind Hard plays here"
	// with honest D-7 framing and links to published evaluations.
	//
	// Uses discrete 10-segment bars and palette-only Tailwind utilities instead of
	// inline `style="..."` so the strict site CSP (`style-src 'self'`) is never violated.
	import { resolve } from '$app/paths';
	import type { CoachRating } from '../protocol-v2.ts';
	import {
		COACH_BOT_HEADING,
		COACH_DISCLAIMER,
		COACH_PRACTICE_ONLY,
		RATING_LABELS,
		formatProb
	} from './coach.ts';
	import {
		formatEvLossBb,
		formatSignedBb,
		formatSignedChips,
		solverGradeClass,
		solverGradeLabel,
		type DeepCoachAdvice
	} from './coach-studio.ts';
	import { REPOSITORY } from './content.ts';
	import RangeMatrix from './RangeMatrix.svelte';

	let { advice, compact = false }: { advice: DeepCoachAdvice; compact?: boolean } = $props();

	let matrixOpenOverride = $state<boolean | null>(null);
	const matrixOpen = $derived(matrixOpenOverride ?? !compact);

	const SEGMENTS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] as const;
	const litCount = (prob: number) => Math.max(prob > 0 ? 1 : 0, Math.round(prob * 10));

	const verdictClass = (rating: CoachRating) =>
		rating === 'solid'
			? 'bg-green-deep text-green-light border-green-light'
			: rating === 'mixed'
				? 'bg-ink text-gold-light border-gold'
				: 'bg-red-deep text-red-light border-red-light';

	const validReport = (path: string | null) =>
		path && path.startsWith('docs/') && !path.includes('..') ? path : null;
</script>

<div class={['coach-card grid min-w-0 gap-3 text-s text-mist', compact && 'gap-2']}>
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
		{@const verdict = advice.verdict}
		<div class={['rounded-[6px] border px-3 py-2', verdictClass(verdict.rating)]} role="status">
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<span class="flex flex-wrap items-center gap-2">
					<strong>{RATING_LABELS[verdict.rating]}</strong>
					{#if verdict.solver_grade}
						<span
							class={[
								'rounded-[4px] border px-2 py-0.5 text-xs',
								solverGradeClass(verdict.solver_grade)
							]}
						>
							{solverGradeLabel(verdict.solver_grade)}
						</span>
					{/if}
					{#if verdict.ev_loss_bb !== undefined && verdict.ev_loss_bb !== null}
						<span class="ev-loss text-xs text-paper">
							EV loss {formatEvLossBb(verdict.ev_loss_bb)}
						</span>
					{/if}
				</span>
				<span>You played: {verdict.label}</span>
			</div>
			<p class="mt-1 text-mist">{verdict.summary}</p>
		</div>
	{/if}

	{#if advice.principles.length}
		<ul class="grid list-disc gap-1 pl-5 leading-[1.4] text-paper">
			{#each advice.principles as line, i (i)}
				<li>{line}</li>
			{/each}
		</ul>
	{/if}

	{#if advice.solver}
		{@const solver = advice.solver}
		<div
			class="solver-breakdown ui-inset grid min-w-0 gap-3 px-3 py-3"
			role="region"
			aria-label="Exact postflop solver breakdown"
		>
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<h4 class="text-gold-light text-shadow-ink">
					Exact postflop solver ({solver.engine})
				</h4>
				<span class="text-xs text-paper-shade">
					{solver.acting_position} · {solver.street} · {solver.iterations} iters ({solver.elapsed_ms}
					ms{solver.timed_out ? ', time-capped' : ''})
				</span>
			</div>

			<dl
				class="grid grid-cols-3 gap-2 text-center lt-460:grid-cols-2"
				aria-label="Solver range and hero summary"
			>
				{#if solver.range_equity !== null}
					<div class="rounded-[4px] border border-slate bg-ink px-2 py-1.5">
						<dt class="text-xs text-paper-shade">Range equity</dt>
						<dd class="text-s text-blue-light">
							{solver.range_equity}%{#if solver.opponent_range_equity !== null}
								<span class="text-xs text-haze"> vs {solver.opponent_range_equity}%</span>
							{/if}
						</dd>
					</div>
				{/if}
				{#if solver.hero && solver.hero.equity !== null}
					<div class="rounded-[4px] border border-slate bg-ink px-2 py-1.5">
						<dt class="text-xs text-paper-shade">Hand equity</dt>
						<dd class="text-s text-green-light">
							{Math.round(solver.hero.equity * 100)}%{#if solver.hero.eqr !== null}
								<span class="text-xs text-haze"> · EQR {solver.hero.eqr.toFixed(2)}</span>
							{/if}
						</dd>
					</div>
				{/if}
				{#if solver.hero && solver.hero.ev_bb !== null}
					<div class="rounded-[4px] border border-slate bg-ink px-2 py-1.5">
						<dt class="text-xs text-paper-shade">Hand EV</dt>
						<dd class="text-s text-gold-light">
							{formatSignedBb(solver.hero.ev_bb)}{#if solver.hero.ev_chips !== null}
								<span class="text-xs text-haze"> ({formatSignedChips(solver.hero.ev_chips)})</span>
							{/if}
						</dd>
					</div>
				{:else if solver.range_ev_bb !== null}
					<div class="rounded-[4px] border border-slate bg-ink px-2 py-1.5">
						<dt class="text-xs text-paper-shade">Range EV</dt>
						<dd class="text-s text-gold-light">
							{formatSignedBb(solver.range_ev_bb)}{#if solver.range_ev_chips !== null}
								<span class="text-xs text-haze"> ({formatSignedChips(solver.range_ev_chips)})</span>
							{/if}
						</dd>
					</div>
				{/if}
			</dl>

			{#if solver.actions.length}
				<ul class="grid gap-1.5" aria-label="Solver action EV and frequencies">
					{#each solver.actions as act (act.index)}
						{@const freq = act.hero_frequency ?? act.range_frequency}
						{@const lit = litCount(freq)}
						<li
							class="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 rounded-[4px] border border-deep-slate bg-ink px-2.5 py-1.5"
						>
							<div class="flex min-w-0 flex-wrap items-center gap-2">
								<span class="truncate text-paper">{act.text || act.label}</span>
								{#if act.grade}
									<span
										class={[
											'rounded-[4px] border px-1.5 py-0.5 text-xs',
											solverGradeClass(act.grade)
										]}
									>
										{solverGradeLabel(act.grade)}
									</span>
								{/if}
							</div>
							<div class="flex items-center gap-2">
								<span class="grid w-[70px] grid-cols-10 gap-[2px] lt-460:hidden" aria-hidden="true">
									{#each SEGMENTS as seg (seg)}
										<span
											class={['h-2.5 rounded-[2px]', seg < lit ? 'bg-blue-light' : 'bg-deep-slate']}
										></span>
									{/each}
								</span>
								<span class="text-right text-gold-light">{formatProb(freq)}</span>
							</div>
							{#if act.hero_ev_bb !== null || act.hero_ev_loss_bb !== null}
								<div class="col-span-2 flex flex-wrap gap-x-3 gap-y-0.5 text-xs text-paper-shade">
									{#if act.hero_ev_bb !== null}
										<span>
											EV <strong class="text-paper">
												{formatSignedBb(act.hero_ev_bb)}
											</strong>{#if act.hero_ev_chips !== null}
												({formatSignedChips(act.hero_ev_chips)} chips){/if}
										</span>
									{/if}
									{#if act.hero_ev_loss_bb !== null}
										<span
											class={act.hero_ev_loss_bb <= 0.05 ? 'text-green-light' : 'text-red-light'}
										>
											Loss {formatEvLossBb(act.hero_ev_loss_bb)}
										</span>
									{/if}
									<span>Range freq {formatProb(act.range_frequency)}</span>
								</div>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}

			{#if solver.range_matrix.length > 0}
				<div class="grid gap-2">
					<div class="flex flex-wrap items-center justify-between gap-2">
						<button
							type="button"
							class="ui-btn small matrix-toggle"
							aria-expanded={matrixOpen}
							onclick={() => (matrixOpenOverride = !matrixOpen)}
						>
							{matrixOpen ? 'Hide 13×13 range matrix' : 'Show 13×13 range matrix'}
						</button>
						<span class="text-xs text-haze">
							Exploitability {solver.exploitability_pct_of_pot}% of pot
						</span>
					</div>
					{#if matrixOpen}
						<RangeMatrix
							cells={solver.range_matrix}
							actions={solver.actions}
							heroHandClass={solver.hero?.hand_class ?? null}
							{compact}
						/>
					{/if}
				</div>
			{/if}

			{#if solver.caveats.length}
				<ul class="grid list-disc gap-1 pl-4 text-xs leading-[1.35] text-haze">
					{#each solver.caveats as caveat, i (i)}
						<li>{caveat}</li>
					{/each}
					<li>{COACH_PRACTICE_ONLY}</li>
				</ul>
			{/if}
		</div>
	{:else if advice.solver_note}
		<p class="solver-note text-xs text-paper-shade">{advice.solver_note}</p>
	{/if}

	{#if advice.bot}
		{@const bot = advice.bot}
		{@const report = validReport(bot.report)}
		<div class="ui-inset grid gap-2 px-3 py-3">
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<h4 class="text-gold-light text-shadow-ink">{COACH_BOT_HEADING}</h4>
				<span class="text-paper-shade">{bot.champion} ({bot.depth_used} bb)</span>
			</div>
			{#if bot.searched && bot.search_action}
				<p
					class="rounded-[4px] border border-blue-light bg-blue-deep px-2.5 py-1.5 text-xs text-blue-light"
				>
					Live HU search chose <strong>
						{bot.search_action}
					</strong>{#if bot.search_seconds !== undefined && bot.search_seconds !== null}
						({bot.search_seconds.toFixed(2)}s){/if}.
				</p>
			{/if}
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
