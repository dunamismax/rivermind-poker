<script lang="ts">
	// A finished hand to step through (P6.1, P15.1): the blinds, each action, each
	// street, the showdown and the result, with the board, the pot, live SPR, every
	// seat's starting/live stacks, cards and bets as they stood, street/decision
	// jumps, Play/Pause auto-stepping, and a clickable Coach verdict overview strip.
	// It opens on the result, so the hand reads as it ended; Back and the left arrow
	// walk it backwards. `replay.ts` builds the steps from the hand the viewer was
	// sent, which holds only the cards they may see.
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import TableCard from './TableCard.svelte';
	import type { CoachRating, HandDetail } from '../protocol-v2.ts';
	import { fetchHandCoach, startPracticeSetup } from './api.ts';
	import CoachCard from './CoachCard.svelte';
	import { COACH_REPLAY_BUTTON, COACH_REPLAY_LIFELIKE_BUTTON } from './coach.ts';
	import {
		PRACTICE_STACK_BBS,
		type DeepCoachAdvice,
		type ExtendedHandCoachResponse,
		type PracticeStackBb
	} from './coach-studio.ts';
	import { TAB_ACTIVE_KEY, TAB_TABLES_KEY, TABLE_KEY } from './connection.svelte.ts';
	import DealCheck from './DealCheck.svelte';
	import {
		activeJumpStage,
		coachOverviewItems,
		heroDecisionSteps,
		liveSeatStack,
		nextDecisionStep,
		parseStartingStacks,
		stepSpr,
		streetJumpTargets
	} from './hand-studio.ts';
	import { buildReplay, stageOf, stepForKey } from './replay.ts';
	import { runItTwiceLines } from './cash-home.ts';
	import { NOTE_TAG_META, noteTooltip } from './notes.ts';
	import { playerNotes } from './notes.svelte.ts';

	let {
		detail,
		roomy = false,
		lifelikeAvailable = false,
		seatRefs = null,
		ephemeral = false,
		onreplay
	}: {
		detail: HandDetail;
		/** On a page of its own: whole cards and larger text where the screen has room. */
		roomy?: boolean;
		/** Whether the server currently serves `RiverMind Lifelike` for replay setup. */
		lifelikeAvailable?: boolean;
		/** Optional live `seat -> public ref` map from an open table for note/tag lookup (P14.2). */
		seatRefs?: Readonly<Record<number, string>> | null;
		/** True for ephemeral external hand imports (Q-18): skips stored `/api/hands/:id/coach` & replay setup. */
		ephemeral?: boolean;
		/** Optional override for "Play it again from here" (used inside the table's review panel). */
		onreplay?: (
			actionIndex: number,
			bot?: string,
			stackBb?: PracticeStackBb | null
		) => Promise<void> | void;
	} = $props();

	const steps = $derived(buildReplay(detail));
	const startingStacks = $derived(parseStartingStacks(detail));
	const streetJumps = $derived(streetJumpTargets(steps));

	/** The step chosen, for the hand it was chosen in; another hand opens on its result. */
	let chosen = $state<{ hand: string; index: number } | null>(null);
	const index = $derived(
		chosen?.hand === detail.hand.hand_id
			? Math.min(chosen.index, steps.length - 1)
			: steps.length - 1
	);
	const step = $derived(steps[index]);
	const last = $derived(steps.length - 1);
	const activeStage = $derived(activeJumpStage(step));
	const spr = $derived(stepSpr(step, startingStacks));
	/** Five places: the cards dealt so far, then empty slots. */
	const board = $derived(Array.from({ length: 5 }, (_, place) => step.board[place]));
	const secondBoard = $derived(
		index === last && detail.second_board?.length
			? Array.from({ length: 5 }, (_, place) => detail.second_board![place])
			: null
	);
	const replayRitLines = $derived(
		index === last && detail.runs && detail.runs.length === 2
			? runItTwiceLines(
					detail.runs,
					(s) => detail.seats.find((item) => item.seat === s)?.name ?? `Seat ${s + 1}`,
					(n) => n.toLocaleString('en-US')
				)
			: []
	);
	/** Seat number of the viewer in this hand. */
	const viewerSeat = $derived(detail.seats.find((s) => s.you)?.seat ?? null);
	const heroDecisions = $derived(heroDecisionSteps(steps, viewerSeat));
	const nextHeroStep = $derived(nextDecisionStep(steps, index, viewerSeat));
	/** 0-based index into `detail.actions` when the current step is one of the viewer's own decisions. */
	const viewerActionIndex = $derived.by(() => {
		if (step.kind !== 'action' || viewerSeat === null || step.acting !== viewerSeat) return null;
		let count = 0;
		for (let i = 0; i < index; i++) if (steps[i].kind === 'action') count++;
		return count;
	});
	let replayStackBb = $state<PracticeStackBb | 'hand'>('hand');

	// Play / Pause auto-stepper (P15.1): always user-initiated, slows under reduced motion,
	// and stops cleanly on manual step, hand switch, end of hand, or unmount.
	let playing = $state(false);
	let playingHandId = $state<string | null>(null);

	function prefersReducedMotion(): boolean {
		if (typeof window === 'undefined') return false;
		return (
			window.matchMedia('(prefers-reduced-motion: reduce)').matches ||
			document.documentElement.dataset.motion === 'off'
		);
	}

	function stopPlay() {
		playing = false;
		playingHandId = null;
	}

	function togglePlay() {
		if (playing) {
			stopPlay();
			return;
		}
		if (steps.length <= 1) return;
		const handId = detail.hand.hand_id;
		if (index >= last) {
			chosen = { hand: handId, index: 0 };
		}
		playingHandId = handId;
		playing = true;
	}

	$effect(() => {
		const handId = detail.hand.hand_id;
		if (!playing || playingHandId !== handId) {
			if (playing && playingHandId !== handId) stopPlay();
			return;
		}
		const cadenceMs = prefersReducedMotion() ? 1600 : 1000;
		const timer = setInterval(() => {
			if (index >= last) {
				stopPlay();
				return;
			}
			chosen = { hand: handId, index: Math.min(last, index + 1) };
		}, cadenceMs);
		return () => clearInterval(timer);
	});

	// Replay coach (P8.6, P10.6, P15.1, P15.3): fetched asynchronously in the background for
	// the full-hand verdict overview strip without blocking initial replay render, while the
	// detailed `CoachCard` opens when the player asks "What would Hard do?" or taps a verdict
	// pill and requests exact `rivermind-solver` postflop solving on demand for postflop spots.
	let coachCache = $state<{ hand: string; data: ExtendedHandCoachResponse } | null>(null);
	let solvedDecisions = $state<Record<string, DeepCoachAdvice>>({});
	let coachLoading = $state(false);
	let solverLoading = $state(false);
	let coachError = $state<string | null>(null);
	let coachOpenHand = $state<string | null>(null);
	let replaying = $state(false);
	const coachData = $derived(coachCache?.hand === detail.hand.hand_id ? coachCache.data : null);
	/** Replay from here supports 2 to 9 seats (P15.3), disabled for ephemeral imports. */
	const canReplayFromHere = $derived(
		!ephemeral &&
			(coachData?.can_replay_from_here ?? (detail.seats.length >= 2 && detail.seats.length <= 9))
	);
	const coachCardOpen = $derived(coachOpenHand === detail.hand.hand_id);
	const coachOverview = $derived(coachData ? coachOverviewItems(steps, coachData.decisions) : []);
	const currentAdvice = $derived.by((): DeepCoachAdvice | null => {
		if (viewerActionIndex === null) return null;
		const key = `${detail.hand.hand_id}:${viewerActionIndex}`;
		if (solvedDecisions[key]) return solvedDecisions[key];
		return coachData?.decisions.find((d) => d.action_index === viewerActionIndex) ?? null;
	});

	$effect(() => {
		const handId = detail.hand.hand_id;
		if (ephemeral || heroDecisions.length === 0) return;
		if (coachCache?.hand === handId) return;
		let cancelled = false;
		fetchHandCoach(handId)
			.then((data) => {
				if (!cancelled && detail.hand.hand_id === handId) {
					coachCache = { hand: handId, data };
				}
			})
			.catch(() => {
				// Non-blocking background overview: errors surface only when explicitly requested.
			});
		return () => {
			cancelled = true;
		};
	});

	async function loadDeepDecision(handId: string, actionIndex: number) {
		const key = `${handId}:${actionIndex}`;
		if (solvedDecisions[key]) return;
		solverLoading = true;
		try {
			const deep = await fetchHandCoach(handId, actionIndex, fetch, {
				solve: true,
				method: 'POST'
			});
			const hit = deep.decisions.find((d) => d.action_index === actionIndex) ?? deep.decisions[0];
			if (hit && detail.hand.hand_id === handId) {
				solvedDecisions = { ...solvedDecisions, [key]: hit };
			}
		} catch {
			// Keep the fast blueprint coaching already displayed if deep solve times out or fails.
		} finally {
			solverLoading = false;
		}
	}

	async function askCoach() {
		if (ephemeral) return;
		const handId = detail.hand.hand_id;
		const actionIdx = viewerActionIndex;
		if (coachData) {
			coachOpenHand = handId;
			if (actionIdx !== null && step.street !== 'pre-flop') {
				void loadDeepDecision(handId, actionIdx);
			}
			return;
		}
		if (coachLoading) return;
		coachLoading = true;
		coachError = null;
		try {
			const data = await fetchHandCoach(handId);
			coachCache = { hand: handId, data };
			coachOpenHand = handId;
			if (actionIdx !== null && step.street !== 'pre-flop') {
				void loadDeepDecision(handId, actionIdx);
			}
		} catch (e) {
			coachError = e instanceof Error ? e.message : String(e);
		} finally {
			coachLoading = false;
		}
	}

	// Automatically enrich opened postflop Coach cards as the user steps across decisions.
	$effect(() => {
		if (ephemeral || !coachCardOpen || viewerActionIndex === null) return;
		if (step.street === 'pre-flop') return;
		const key = `${detail.hand.hand_id}:${viewerActionIndex}`;
		if (solvedDecisions[key]) return;
		void loadDeepDecision(detail.hand.hand_id, viewerActionIndex);
	});

	async function replayFromHere(actionIndex: number, bot?: string) {
		if (ephemeral || replaying) return;
		stopPlay();
		replaying = true;
		coachError = null;
		const chosenStack = replayStackBb === 'hand' ? null : replayStackBb;
		try {
			if (onreplay) {
				await onreplay(actionIndex, bot, chosenStack);
				return;
			}
			const started = await startPracticeSetup({
				kind: 'replay',
				...(bot ? { bot } : {}),
				hand_id: detail.hand.hand_id,
				action_index: actionIndex,
				seats: detail.seats.length,
				...(chosenStack !== null ? { stack_bb: chosenStack } : {})
			});
			try {
				localStorage.setItem(TABLE_KEY, JSON.stringify(started.table_id));
				sessionStorage.setItem(TAB_TABLES_KEY, JSON.stringify([started.table_id]));
				sessionStorage.setItem(TAB_ACTIVE_KEY, JSON.stringify(started.table_id));
			} catch {
				// Ignore storage errors in restricted contexts.
			}
			await goto(resolve('/'));
		} catch (e) {
			coachError = e instanceof Error ? e.message : String(e);
		} finally {
			replaying = false;
		}
	}

	let root = $state<HTMLElement>();
	let back = $state<HTMLButtonElement>();
	let next = $state<HTMLButtonElement>();

	function go(to: number) {
		stopPlay();
		const target = Math.max(0, Math.min(last, to));
		// A button about to be disabled would take the keyboard with it: hand the
		// focus to the one that still works.
		const focused = document.activeElement;
		if (focused instanceof HTMLButtonElement && root?.contains(focused)) {
			const backwards = focused.dataset.go === 'first' || focused.dataset.go === 'back';
			if (target === 0 && backwards) next?.focus();
			if (target === last && focused.dataset.go && !backwards) back?.focus();
		}
		chosen = { hand: detail.hand.hand_id, index: target };
	}

	function jumpToVerdict(stepIndex: number) {
		go(stepIndex);
		coachOpenHand = detail.hand.hand_id;
	}

	function onkey(event: KeyboardEvent) {
		if (event.defaultPrevented) return;
		if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
		const target = event.target;
		if (!(target instanceof Node && root?.contains(target))) {
			// Elsewhere on the page only the arrows step the hand, and never from a
			// field, where they move the caret or change the value.
			if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
			if (target instanceof Element && target.closest('input, select, textarea')) return;
		}
		const to = stepForKey(event.key, index, steps.length);
		if (to === null) return;
		event.preventDefault();
		go(to);
	}

	const chips = (n: number) => n.toLocaleString('en-US');
	const signed = (n: number) => (n > 0 ? `+${chips(n)}` : chips(n));
	/** A result's colour: won, lost or even. */
	const tone = (net: number) =>
		net > 0 ? 'won text-green-light' : net < 0 ? 'lost text-red-light' : 'text-paper-shade';

	const overviewPillTone = (rating: CoachRating) =>
		rating === 'solid'
			? 'border-green-light bg-green-deep text-green-light'
			: rating === 'mixed'
				? 'border-gold bg-ink text-gold-light'
				: 'border-red-light bg-red-deep text-red-light';

	const tag = 'tag bg-ink px-3 text-s text-violet-light';
	const goldTag = 'tag gold bg-gold px-3 text-s text-ink';
	const quiet = 'tag bg-ink px-3 text-s text-paper-shade';
	const control = 'ui-btn small px-0';
	// Whole cards where a page has room; otherwise the compact peek.
	const whole =
		'ge-600:h-auto ge-600:w-auto ge-600:overflow-visible ge-600:[--k:1] ge-600:[&>.card+.card]:-ml-13';
</script>

<svelte:window onkeydown={onkey} />

<div
	class={['replay grid gap-4 text-mist', !roomy && 'text-s']}
	bind:this={root}
	data-step={index + 1}
	data-steps={steps.length}
>
	<div class="grid grid-cols-[repeat(4,1fr)] gap-2" role="group" aria-label="Steps of the hand">
		<button
			type="button"
			class={control}
			data-go="first"
			disabled={index === 0}
			onclick={() => go(0)}
		>
			First
		</button>
		<button
			type="button"
			class={control}
			data-go="back"
			aria-keyshortcuts="ArrowLeft"
			disabled={index === 0}
			bind:this={back}
			onclick={() => go(index - 1)}
		>
			Back
		</button>
		<button
			type="button"
			class={control}
			data-go="next"
			aria-keyshortcuts="ArrowRight"
			disabled={index === last}
			bind:this={next}
			onclick={() => go(index + 1)}
		>
			Next
		</button>
		<button
			type="button"
			class={control}
			data-go="last"
			disabled={index === last}
			onclick={() => go(last)}
		>
			Last
		</button>
	</div>
	<div
		class="flex min-w-0 flex-wrap items-center gap-2"
		role="group"
		aria-label="Street jumps and playback"
	>
		{#each streetJumps as target (target.id)}
			<button
				type="button"
				class="ui-btn small choice px-3"
				data-street-jump={target.id}
				aria-pressed={activeStage === target.id}
				disabled={target.stepIndex === null}
				onclick={() => target.stepIndex !== null && go(target.stepIndex)}
			>
				{target.label}
			</button>
		{/each}
		<button
			type="button"
			class="ui-btn small px-3"
			data-next-decision
			disabled={nextHeroStep === null}
			onclick={() => nextHeroStep !== null && go(nextHeroStep)}
		>
			Next decision
		</button>
		<button
			type="button"
			class="ui-btn small choice px-3"
			data-replay-play
			aria-pressed={playing}
			disabled={steps.length <= 1}
			onclick={togglePlay}
		>
			{playing ? 'Pause' : 'Play'}
		</button>
	</div>
	<div class="flex min-w-0 flex-wrap items-baseline justify-between gap-x-4 gap-y-1 text-s">
		<span class="text-paper-shade">{stageOf(step)} · step {index + 1} of {steps.length}</span>
		<span class="flex flex-wrap items-baseline gap-x-3 gap-y-1">
			<span class="text-gold-light text-shadow-ink">Pot {chips(step.pot)}</span>
			{#if spr}
				<span
					class="spr tag bg-ink px-2 text-s text-paper-shade"
					title="Effective stack {chips(spr.effectiveStack)} / pot {chips(spr.pot)}"
				>
					SPR {spr.label}
				</span>
			{/if}
		</span>
	</div>
	<!-- Room for three lines, so a short step and a long one leave the board where it is. -->
	<div class="grid min-h-32 content-start gap-1 text-s leading-[1.4] text-paper" role="status">
		{#each step.lines as line, i (i)}<p>{line}</p>{/each}
	</div>
	<!-- Where the board's places overlap, each empty slot's edge is cut out of the
	     card before it (as far as they overlap), so the row reads as single edges, not crossed ones.
	     They overlap by --lap: 24px (14px on a page of its own), and by more where five cards would
	     not fit the board's width (100cqw). A card's unit snaps to whole device pixels, so at 1.5
	     device pixels per CSS pixel a card is a third wider than at 1 or 2, and the row was wider
	     than a table's side column or a phone. 355 is five cards' width in card units. -->
	<div
		class={[
			'board flex [container-type:inline-size]',
			roomy
				? 'gap-2 lt-600:[&>.card]:[--lap:max(14px,(355_*_var(--card-a)_+_16px_-_100cqw)_/_4)] lt-600:[&>.card+.card]:ml-[calc(-1*var(--lap))] lt-600:[&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]'
				: '[&>.card]:[--lap:max(24px,(355_*_var(--card-a)_-_100cqw)_/_4)] [&>.card+.card]:ml-[calc(-1*var(--lap))] [&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]'
		]}
		role="group"
		aria-label={secondBoard ? 'Board 1' : 'Board'}
	>
		{#each board as card, i (i)}
			<TableCard {card} />
		{/each}
	</div>
	{#if secondBoard}
		<div class="grid gap-1" data-replay-rit>
			<span class="text-xs text-gold-light">Board 2 (Run It Twice)</span>
			<div
				class={[
					'board flex [container-type:inline-size]',
					roomy
						? 'gap-2 lt-600:[&>.card]:[--lap:max(14px,(355_*_var(--card-a)_+_16px_-_100cqw)_/_4)] lt-600:[&>.card+.card]:ml-[calc(-1*var(--lap))] lt-600:[&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]'
						: '[&>.card]:[--lap:max(24px,(355_*_var(--card-a)_-_100cqw)_/_4)] [&>.card+.card]:ml-[calc(-1*var(--lap))] [&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]'
				]}
				role="group"
				aria-label="Board 2"
			>
				{#each secondBoard as card, i (i)}
					<TableCard {card} />
				{/each}
			</div>
			{#each replayRitLines as line (line.run)}
				<p class="text-s text-gold">{line.text}</p>
			{/each}
		</div>
	{/if}
	<ul class="seats grid gap-1">
		{#each step.seats as seat (seat.seat)}
			{@const acting = step.acting === seat.seat}
			{@const startStack = startingStacks.get(seat.seat) ?? null}
			{@const liveStack = liveSeatStack(step, seat.seat, startingStacks)}
			{@const seatNote = playerNotes.forSeat({
				ref: seatRefs?.[seat.seat] ?? (seat as { ref?: string | null }).ref ?? null,
				name: seat.name,
				kind: seat.kind,
				you: seat.you
			})}
			{@const noteTagMeta = seatNote?.tag ? NOTE_TAG_META[seatNote.tag] : null}
			{@const seatNoteHint = noteTooltip(seatNote)}
			<li
				class={[
					'grid items-center border-b-2 border-deep-slate px-2 py-2',
					roomy
						? 'grid-cols-[minmax(0,1fr)_auto_90px] gap-5 lt-600:gap-3'
						: 'grid-cols-[minmax(0,1fr)_auto_80px] gap-3',
					acting && 'bg-deep-slate'
				]}
				class:you={seat.you}
				class:acting
			>
				<div class="min-w-0 grid gap-1">
					<span class="who flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
						{#if acting}<span class="text-gold-light" aria-hidden="true">→</span>{/if}
						<!-- A folded name is dimmed by its colour, not by opacity, so it keeps its contrast (P6.6). -->
						<span
							class={[
								'max-w-full truncate',
								seat.folded ? 'text-haze' : seat.you && 'text-gold-light'
							]}
						>
							{seat.name}
						</span>
						{#if noteTagMeta}
							<span
								class={[
									'note-tag inline-flex items-center gap-1 rounded-[4px] border px-2 text-xs',
									noteTagMeta.badgeClass
								]}
								data-note-tag={noteTagMeta.id}
								title={seatNoteHint ?? noteTagMeta.description}
							>
								<span
									class={['inline-block size-3 rounded-full', noteTagMeta.dotClass]}
									aria-hidden="true"
								></span>
								{noteTagMeta.label}
							</span>
						{:else if seatNoteHint}
							<span
								class="note-tag inline-flex items-center gap-1 rounded-[4px] border border-gold bg-ink px-2 text-xs text-gold-light"
								data-note-tag="note"
								title={seatNoteHint}
							>
								Note
							</span>
						{/if}
						{#if seat.kind === 'bot'}<span class={tag}>Bot</span>{/if}
						{#if seat.you}<span class={goldTag}>You</span>{/if}
						{#if detail.button === seat.seat}<span class={tag}>Button</span>{/if}
						{#if seat.folded}<span class={quiet}>Folded</span>{:else if seat.allIn}<span
								class={quiet}
							>
								All-in
							</span>{:else if seat.mucked}<span class={quiet}>Mucked</span>{/if}
					</span>
					{#if startStack !== null && liveStack !== null}
						<span class="seat-stack flex flex-wrap gap-x-2 text-xs text-paper-shade">
							{#if step.kind === 'result'}
								<span>Final {chips(liveStack)}</span>
								<span class="text-haze">Start {chips(startStack)}</span>
							{:else}
								<span>Stack {chips(liveStack)}</span>
								<span class="text-haze">Start {chips(startStack)}</span>
							{/if}
						</span>
					{/if}
				</div>
				<!-- The viewer's cards as they held them; anyone else's face down until shown. -->
				<span
					class={[
						'hole flex gap-2',
						(seat.cards || !seat.folded) && 'card-peek',
						roomy && whole,
						seat.folded && 'opacity-55'
					]}
					role={seat.cards || !seat.folded ? 'group' : undefined}
					aria-label={seat.cards ? 'Cards' : seat.folded ? undefined : 'Cards not shown'}
				>
					{#if seat.cards}
						{#each seat.cards as card (`${card.rank}${card.suit}`)}<TableCard {card} />{/each}
					{:else if !seat.folded}
						<TableCard card={null} /><TableCard card={null} />
					{/if}
				</span>
				<span class="amount text-right">
					{#if seat.net !== null}
						<span class={['net', tone(seat.net)]}>{signed(seat.net)}</span>
					{:else if seat.bet > 0}
						<span class="bet inline-flex items-center gap-2 text-paper">
							<span class="sprite chip chip-gold size-7" aria-hidden="true"></span><span
								class="sr-only"
							>
								Bet
							</span>
							{chips(seat.bet)}
						</span>
					{/if}
				</span>
			</li>
		{/each}
	</ul>
	{#if coachOverview.length > 0}
		<div
			class="coach-overview grid gap-2 border-t-2 border-deep-slate pt-3"
			role="group"
			aria-label="Coach verdict overview"
		>
			<div
				class="flex min-w-0 flex-wrap items-baseline justify-between gap-2 text-xs text-paper-shade"
			>
				<span>Coach overview</span>
				<span>Jump to a decision</span>
			</div>
			<div class="flex min-w-0 flex-wrap gap-2">
				{#each coachOverview as item (item.actionIndex)}
					{@const active = index === item.stepIndex}
					<button
						type="button"
						class={[
							'cursor-pointer rounded-[6px] border px-3 py-1.5 text-s font-[600]',
							overviewPillTone(item.rating),
							active && 'outline-2 outline-offset-1 outline-gold-light'
						]}
						data-coach-jump={item.actionIndex}
						data-coach-rating={item.rating}
						aria-current={active ? 'step' : undefined}
						title="{item.streetLabel}: {item.actionLabel} ({item.ratingLabel})"
						onclick={() => jumpToVerdict(item.stepIndex)}
					>
						{item.streetLabel} · {item.ratingLabel}
					</button>
				{/each}
			</div>
		</div>
	{/if}
	{#if !ephemeral && viewerActionIndex !== null}
		<div class="replay-coach grid gap-3 border-t-2 border-deep-slate pt-3">
			<div class="flex flex-wrap items-center gap-3">
				{#if !coachCardOpen}
					<button
						type="button"
						class="ui-btn small blue"
						disabled={coachLoading}
						onclick={askCoach}
					>
						{coachLoading ? 'Checking…' : 'What would Hard do?'}
					</button>
				{/if}
				{#if canReplayFromHere}
					<button
						type="button"
						class="ui-btn small amber"
						disabled={replaying}
						onclick={() => replayFromHere(viewerActionIndex)}
					>
						{replaying ? 'Setting up…' : COACH_REPLAY_BUTTON}
					</button>
					{#if lifelikeAvailable}
						<button
							type="button"
							class="ui-btn small"
							disabled={replaying}
							onclick={() => replayFromHere(viewerActionIndex, 'lifelike')}
						>
							{replaying ? 'Setting up…' : COACH_REPLAY_LIFELIKE_BUTTON}
						</button>
					{/if}
					<label class="flex items-center gap-1.5 text-xs text-paper-shade">
						<span>Depth</span>
						<select
							class="ui-field py-1 text-xs"
							aria-label="Replay stack depth"
							bind:value={replayStackBb}
						>
							<option value="hand">Hand stacks</option>
							{#each PRACTICE_STACK_BBS as depth (depth)}
								<option value={depth}>{depth} BB</option>
							{/each}
						</select>
					</label>
				{/if}
			</div>
			{#if solverLoading && coachCardOpen}
				<p class="text-xs text-paper-shade" role="status">Running postflop solver…</p>
			{/if}
			{#if coachError}
				<p class="text-s text-red-light" role="alert">{coachError}</p>
			{/if}
			{#if coachCardOpen && currentAdvice}
				<CoachCard advice={currentAdvice} compact={!roomy} />
			{/if}
		</div>
	{/if}
</div>
<!-- The deal's check (P7.9) sits below the replay, outside it: its result is a status of its own. -->
{#if detail.deal}<DealCheck {detail} />{/if}
