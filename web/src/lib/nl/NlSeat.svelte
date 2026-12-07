<script lang="ts">
	import { preferences } from './preferences.svelte.ts';
	import type { SeatInfo, Turn } from '../protocol-v2.ts';
	import { formatAmount } from './bet.ts';
	import { botLabel, podName, seatAvatarClass, seatLabel, seatStatus } from './faces.ts';
	import { cardKey } from './hand-name.ts';
	import { clockLeft } from './layout.ts';
	import { NOTE_TAG_META, type PlayerNoteTag } from './notes.ts';
	import { type ActionBadge } from './table.ts';
	import { bountyText } from './tournament.ts';
	import TableCard from './TableCard.svelte';
	import type { SeatVoice } from './voice.svelte.ts';
	import { SEAT_VOICE_TEXT, seatVoiceText } from './voice-words.ts';

	let {
		info,
		place,
		side = 'bottom',
		me = false,
		button = false,
		turn = null,
		now,
		won = 0,
		reaction = null,
		relation = '',
		voice = null,
		madeHand = null,
		actionPill = null,
		winningCards = null,
		showdownDim = false,
		timeBank = null,
		bigBlind = 0,
		displayInBb = false,
		noteTag = null,
		noteText = null,
		bounty = null,
		onselect
	}: {
		info: SeatInfo;
		place: string;
		/** Which way the seat faces the middle (see layout.ts sideOf). */
		side?: string;
		me?: boolean;
		button?: boolean;
		turn?: Turn | null;
		/** The server's time now, for the turn clock. */
		now: number;
		won?: number;
		/** A reaction showing beside the seat (P4.5). */
		reaction?: string | null;
		/** `Muted` or `Blocked` when the viewer muted or blocked this player. */
		relation?: string;
		/** This person in table voice, while the viewer is in it (P4C.6). */
		voice?: SeatVoice | null;
		/** Live best made-hand readout for the viewer's seat (P13.2). */
		madeHand?: string | null;
		/** Transient action pill shown briefly on the seat plate (P13.2). */
		actionPill?: ActionBadge | null;
		/** Winning 5-card keys for this seat at showdown (P13.2). */
		winningCards?: ReadonlySet<string> | null;
		/** Dim non-winning cards during a showdown highlight (P13.2). */
		showdownDim?: boolean;
		/** Remaining time bank seconds for the viewer's seat (P13.2). */
		timeBank?: number | null;
		/** Big blind size for BB display mode (P13.1). */
		bigBlind?: number;
		/** Display stack and won amounts in big blinds (P13.1). */
		displayInBb?: boolean;
		/** Private color tag saved by the viewer for this human opponent (P14.2). */
		noteTag?: PlayerNoteTag | null;
		/** Private note text saved by the viewer (used for tooltip & indicator only, P14.2). */
		noteText?: string | null;
		/** Live PKO play-chip bounty for this seat in a Progressive Knockout tournament (P16.2). */
		bounty?: number | null;
		/** Opens the menu to mute, block, report, tag or note this player; set only for other people. */
		onselect?: () => void;
	} = $props();

	const formatAmt = (n: number) => formatAmount(n, bigBlind, displayInBb);

	const SEGMENTS = 12;
	const acting = $derived(turn !== null && turn.seat === info.seat);
	const clock = $derived(acting && turn ? clockLeft(turn, now) : null);
	/** The bar: the time left, never shorter than its own rounded ends. */
	const barWidth = $derived(clock ? Math.max(1.5, clock.fraction * SEGMENTS * 3) : 0);
	const status = $derived(seatStatus(info));
	const label = $derived(seatLabel(info, me));
	const frame = $derived(acting ? 'ui-glow' : me ? 'ui-gold' : 'ui-panel');
	const dim = $derived(info.folded || info.sitting_out);
	const tagMeta = $derived(noteTag ? NOTE_TAG_META[noteTag] : null);
	const noteHint = $derived.by(() => {
		const trimmed = noteText?.trim() ?? '';
		if (tagMeta && trimmed) return `${tagMeta.label}: ${trimmed}`;
		if (tagMeta) return `${tagMeta.label} (${tagMeta.description})`;
		return trimmed || null;
	});

	// On phones (`phone:`, which is also a tablet held upright, where `tab:` then
	// adjusts it) the other players are compact pods centred on their place, with a
	// small card-back badge; the cards they show sit by the pod, towards the
	// middle. The viewer keeps a full seat with large cards, on a phone (`pocket:`)
	// as wide as the pods on the bottom corners leave between them. A phone held sideways
	// (`side:`, P6.0d) has the pods on the wide oval and a smaller seat for the viewer.
	const seat = $derived(
		me
			? 'z-2 w-[calc(var(--seat-w,176px)_+_32px)] [--k:1.4] lap:w-86 lap:[--k:1] phone:w-110 phone:-translate-y-[calc(50%_+_10px)] tab:w-120 tab:[--k:1.4] pocket:w-[min(220px,calc(75%-92px))] side:w-88 side:[--k:0.75]'
			: 'z-1 w-[var(--seat-w,176px)] [--k:1] phone:w-42 phone:text-s phone:[--k:0.5] tab:w-75 tab:text-m'
	);
	/**
	 * Where a pod's shown cards go, by the side of the table it sits on: under a seat
	 * in the top row, beside one at the side, and above one on a bottom corner, where
	 * the viewer's own seat is beside it (a tablet has room next to the pod's top).
	 */
	const SHOWN: Record<string, string> = {
		'side-left': 'phone:top-1/2 phone:left-[calc(100%+2px)] phone:-translate-y-1/2',
		'side-right': 'phone:top-1/2 phone:right-[calc(100%+2px)] phone:-translate-y-1/2',
		'side-top': 'phone:top-[calc(100%+20px)] phone:left-1/2 phone:-translate-x-1/2',
		'side-low-left':
			'phone:bottom-[calc(100%-4px)] phone:left-0 tab:bottom-1/2 tab:left-[calc(100%+2px)]',
		'side-low-right':
			'phone:bottom-[calc(100%-4px)] phone:right-0 tab:bottom-1/2 tab:right-[calc(100%+2px)]'
	};
	/**
	 * The card-back badge peeks out over a top corner of the pod: the one towards the
	 * middle, or the outer one on a bottom corner of the table, whose bet sits over the
	 * inner one.
	 */
	const BADGE: Record<string, string> = {
		'side-left': 'phone:-right-4',
		'side-top': 'phone:-right-4',
		'side-right': 'phone:-left-4',
		'side-low-left': 'phone:-left-4',
		'side-low-right': 'phone:-right-4'
	};
	/** A pod wears the dealer button on a corner the badge and the bet leave free. */
	const DEALER: Record<string, string> = {
		'side-left': 'phone:-top-6 phone:right-auto phone:-left-3',
		'side-top': 'phone:-top-6 phone:right-auto phone:-left-3',
		'side-right': 'phone:-top-6 phone:-right-3',
		'side-low-left': 'phone:top-auto phone:right-auto phone:-bottom-4 phone:-left-3',
		'side-low-right': 'phone:top-auto phone:-right-3 phone:-bottom-4'
	};
	/** On a bottom corner the button sits on the pod's outer end, and the stack moves over for it. */
	const DEALER_ROOM: Record<string, string> = {
		'side-low-left': 'phone:pl-5',
		'side-low-right': 'phone:pr-5'
	};
	// A bot's seat leaves out the site's name, and its pod also the other words its name
	// shares with the rest ("Easy 4"). The whole name stays in the seat's label and title,
	// and in its text, hidden, which the browser tests read.
	const parts = $derived(!me && info.kind === 'bot' ? podName(info.name) : null);
	const tag =
		'mt-1 bg-ink px-3 text-s leading-10 whitespace-nowrap rounded-[4px] phone:px-2 phone:text-xs phone:leading-7 tab:text-s tab:leading-10';
	/** The glyph and the words for this person's place in table voice. */
	const VOICE: Record<SeatVoice['state'], { glyph: string; text: string }> = {
		talking: { glyph: 'voice-mic', text: SEAT_VOICE_TEXT.talking },
		muted: { glyph: 'voice-mic-muted', text: SEAT_VOICE_TEXT.muted },
		deafened: { glyph: 'voice-phones-muted', text: SEAT_VOICE_TEXT.deafened },
		listening: { glyph: 'voice-phones', text: SEAT_VOICE_TEXT.listening },
		out: { glyph: 'voice-out', text: SEAT_VOICE_TEXT.out }
	};
	const voiceTag = $derived(voice ? VOICE[voice.state] : null);
	const voiceText = $derived(voice && voiceTag ? seatVoiceText(voice) : '');
	const lamp = $derived(
		clock?.bank
			? 'fill-red-light'
			: clock && clock.fraction < 0.3
				? 'fill-warn'
				: 'fill-green-light'
	);
	/** WCAG AA high-contrast palette tones for transient seat action pills (P13.2). */
	const ACTION_TONE: Record<ActionBadge['kind'], string> = {
		check: 'bg-green-deep text-green-light',
		call: 'bg-blue-deep text-blue-light',
		bet: 'bg-amber-deep text-gold-light',
		raise: 'bg-amber-deep text-gold-light',
		fold: 'bg-ink text-haze',
		all_in: 'bg-red-dark text-white'
	};
	const pillBase =
		'pointer-events-none absolute -top-5 left-1/2 z-3 -translate-x-1/2 rounded-full px-3 py-0 text-xs leading-8 whitespace-nowrap [box-shadow:0_0_0_1px_var(--edge),var(--elevation-1)] phone:px-2 phone:leading-7';
</script>

<div
	class="seat absolute grid -translate-1/2 grid-cols-1 justify-items-center text-m leading-[1.2] {place} {side} {seat}"
	class:me
	class:acting
	class:dim
	role="group"
	aria-label={label}
	data-seat={info.seat}
>
	<div
		class={[
			'hand flex justify-center',
			!info.cards && 'backs',
			dim && 'opacity-55',
			!me &&
				'phone:absolute phone:z-2 phone:justify-start phone:overflow-hidden tab:overflow-visible',
			!me && SHOWN[side],
			!me && !info.cards && 'phone:hidden'
		]}
	>
		{#if info.cards}
			{#each info.cards as card (cardKey(card))}
				{@const isWin = winningCards?.has(cardKey(card)) ?? false}
				<TableCard {card} highlight={isWin} dimmed={showdownDim && !isWin} />
			{/each}
		{:else if info.has_cards}
			<TableCard card={null} />
			<TableCard card={null} />
		{/if}
	</div>
	<div
		class={[
			'plate relative flex min-h-26 w-full items-center gap-4 px-2 py-1 phone:min-h-0 phone:gap-2 phone:px-1',
			frame,
			me ? 'phone:py-0' : 'phone:block phone:pt-1 phone:pb-0 phone:text-center',
			!me && button && DEALER_ROOM[side],
			acting && 'animate-nudge',
			voice?.speaking && 'speaking outline-2 outline-offset-2 outline-green-light animate-speak'
		]}
	>
		<span
			class={[
				'sprite avatar lap:size-12',
				seatAvatarClass(info, me ? preferences.avatar : null),
				dim && 'opacity-55',
				!me && 'phone:hidden'
			]}
			aria-hidden="true"
		></span>
		{#if tagMeta}
			<!-- Private color tag accent strip on the plate edge (0px flow shift, P14.2). -->
			<span
				class={[
					'note-ring pointer-events-none absolute inset-y-1 left-0 w-[3px] rounded-full',
					tagMeta.barClass
				]}
				data-note-tag={tagMeta.id}
				aria-hidden="true"
			></span>
		{/if}
		<div class="who min-w-0 flex-1">
			{#if onselect}
				<button
					type="button"
					class={[
						'name pick block w-full cursor-pointer truncate text-left text-shadow-ink hover:text-gold-light hover:underline focus-visible:text-gold-light focus-visible:underline',
						dim && 'text-haze'
					]}
					title={noteHint ? `${info.name} · ${noteHint}` : info.name}
					aria-haspopup="dialog"
					aria-label="{info.name}: mute, block or report"
					onclick={onselect}
				>
					{#if tagMeta}<span
							class={[
								'note-dot mr-2 inline-block size-4 shrink-0 rounded-full align-middle [box-shadow:0_0_0_1px_var(--color-ink)] phone:mr-1 phone:size-3',
								tagMeta.dotClass
							]}
							aria-hidden="true"
						></span>{:else if noteHint}<span
							class="note-dot mr-2 inline-block size-4 shrink-0 rounded-full border border-gold bg-ink align-middle phone:mr-1 phone:size-3"
							aria-hidden="true"
						></span>{/if}{info.name}
				</button>
			{:else}
				<div
					class={['name truncate text-shadow-ink', dim ? 'text-haze' : me && 'text-gold']}
					title={info.name}
				>
					{#if parts}{#each parts as part, i (i)}{#if part.pod}{part.text}{:else}<span
									class={part.house ? 'hidden' : 'phone:hidden'}
								>
									{part.text}
								</span>{/if}{/each}{:else}{info.name}{/if}
				</div>
			{/if}
			<div
				class={[
					'stack flex items-center gap-3 text-shadow-ink',
					dim ? 'text-haze' : 'text-gold-light',
					!me && 'phone:justify-center phone:gap-2'
				]}
			>
				<span class="sprite chip chip-gold size-7 phone:size-[11px]" aria-hidden="true"></span><span
					class="truncate"
				>
					{formatAmt(info.stack)}
				</span>
				{#if voice && voiceTag}
					<span
						class={[
							'voice ml-auto flex items-center',
							!me && 'phone:ml-0',
							voice.mutedByMe && 'opacity-60'
						]}
						title={voiceText}
						data-voice={voice.state}
						data-speaking={voice.speaking ? 'true' : undefined}
					>
						<span
							class="sprite voice-glyph {voiceTag.glyph} size-11 phone:size-[11px] tab:size-11"
							aria-hidden="true"
						></span>
						<span class="sr-only">{voiceText}</span>
					</span>
				{/if}
			</div>
		</div>
		{#if actionPill}
			<span
				class={['action-pill animate-fade', pillBase, ACTION_TONE[actionPill.kind]]}
				data-action-badge={actionPill.kind}
			>
				{actionPill.label}
			</span>
		{:else if me && madeHand}
			<span
				class={['made-hand max-w-[calc(100%-8px)] truncate bg-ink text-gold-light', pillBase]}
				title={madeHand}
				data-made-hand
			>
				{madeHand}
			</span>
		{/if}
		{#if reaction}<div
				class="bubble ui-paper pointer-events-none absolute bottom-[calc(100%+4px)] left-1/2 z-4 -translate-x-1/2 animate-fade px-4 py-1 text-s leading-10 whitespace-nowrap text-ink"
				role="status"
			>
				<span class="sr-only">{info.name}: </span>{reaction}
			</div>{/if}
		{#if clock && !me}
			<!-- Another seat's time left, on a wide table: a bar along the plate's lower edge,
			     which takes no room among the tags and bets under the seat. -->
			<svg
				class="clock-edge pointer-events-none absolute -bottom-[5px] left-2 block h-[3px] w-[calc(100%-8px)] overflow-hidden rounded-full phone:hidden"
				viewBox="0 0 36 1"
				preserveAspectRatio="none"
				aria-hidden="true"
			>
				<rect class="fill-ink" width="36" height="1" />
				<rect class={lamp} width={Math.max(0.5, clock.fraction * 36)} height="1" />
			</svg>
		{/if}
		{#if button}<span
				class={[
					'sprite dealer-button dealer absolute -top-7 -right-5 phone:size-9',
					me ? 'phone:-top-5 phone:-right-4' : DEALER[side]
				]}
				title="Dealer button"
			></span>{/if}
		{#if info.has_cards && !info.cards}
			<span
				class={[
					'sprite mini-cards hidden',
					preferences.back,
					!me && 'phone:absolute phone:-top-12 phone:-z-1 phone:block phone:h-13 phone:w-14',
					!me && BADGE[side]
				]}
				aria-hidden="true"
			></span>
		{/if}
	</div>
	<!-- Nothing here changes the seat's size, so the plate stays where it is when a tag or
	     the turn's clock comes and goes: the viewer's hang under the seat, and another
	     seat keeps a row for its tags. A pod's clock hangs under its tags; on a wide
	     table another seat's is the bar on its plate. -->
	<div
		class={[
			'below grid justify-items-center phone:grid-cols-1',
			me
				? 'absolute inset-x-0 top-full'
				: 'relative min-h-11 phone:absolute phone:inset-x-0 phone:top-full phone:min-h-0'
		]}
	>
		<div
			class="tags flex min-h-0 justify-center gap-3 phone:w-full phone:flex-wrap phone:gap-x-1 phone:gap-y-0"
		>
			{#if info.kind === 'bot'}
				<span class="bot text-violet-light {tag}">
					Bot{#if !info.name.startsWith(botLabel(info.bot))}<span class="kind phone:hidden">
							· {botLabel(info.bot)}
						</span>{/if}
				</span>
			{/if}
			{#if info.host}
				<span class="host-tag border border-gold bg-ink text-gold-light {tag}" data-host-badge>
					Host
				</span>
			{/if}
			{#if info.sit_out_next_bb && !info.sitting_out}
				<span
					class="sit-out-bb-tag border border-gold bg-ink text-gold-light {tag}"
					data-sit-out-bb-badge
				>
					Next BB
				</span>
			{/if}
			{#if bounty !== null && bounty > 0}
				<span
					class="bounty border border-gold bg-amber-deep text-gold-light {tag}"
					data-pko-bounty={bounty}
					title="PKO play-chip bounty: {bounty.toLocaleString('en-US')} play chips"
				>
					{bountyText(bounty)}
				</span>
			{/if}
			{#if status}<span class="status text-paper-shade {tag}">{status}</span>{/if}
			{#if relation}<span class="status muted text-red-light {tag}">{relation}</span>{/if}
		</div>
		{#if clock}
			<div
				class={[
					'clock mt-2 items-center gap-3 text-s whitespace-nowrap text-shadow-ink phone:mt-1 phone:gap-2',
					me ? 'flex' : 'absolute top-full left-1/2 hidden -translate-x-1/2 phone:flex',
					clock.bank
						? 'bank text-red-light'
						: clock.fraction < 0.3
							? 'low text-gold'
							: 'text-green-light'
				]}
			>
				<!-- The time left, as one smooth rounded bar. -->
				<svg
					class="block h-4 w-37"
					viewBox="0 0 {SEGMENTS * 3 + 1} 4"
					aria-hidden="true"
					shape-rendering="geometricPrecision"
				>
					<rect
						class="clock-track fill-deep-slate"
						x="0.5"
						y="1.25"
						width={SEGMENTS * 3}
						height="1.5"
						rx="0.75"
					/>
					<rect
						class={['clock-fill', lamp]}
						x="0.5"
						y="1.25"
						width={barWidth}
						height="1.5"
						rx="0.75"
					/>
				</svg>
				<span class={['secs', !me && 'phone:hidden']}>
					{clock.bank
						? 'Bank '
						: ''}{clock.seconds}s{#if me && !clock.bank && timeBank !== null && timeBank > 0}<span
							class="bank-reserve ml-2 text-mist"
							title="Time bank reserve"
						>
							· +{Math.ceil(timeBank)}s
						</span>{/if}
				</span>
			</div>
		{/if}
	</div>
	{#if won > 0}<div
			class="won pointer-events-none absolute top-0 left-1/2 z-3 -translate-x-1/2 -translate-y-[60%] animate-rise text-l text-gold [text-shadow:0_1px_2px_var(--color-ink),0_0_6px_rgb(0_0_0/0.6)] phone:text-m"
			role="status"
		>
			+{formatAmt(won)}
		</div>{/if}
</div>

<style>
	/*
	 * The cards' geometry follows the card unit they are drawn at: --hand-a is one
	 * card unit as PlayingCard snaps it, so the fan and the overlap with the plate
	 * keep to whole device pixels. Everything else about the seat is utilities.
	 */
	.hand {
		--hand-a: calc(
			1px *
				max(
					min(var(--card-min, 1), round(down, var(--dpr, 1), 1)),
					round(nearest, calc(var(--k) * var(--dpr, 1)), 1)
				) /
				var(--dpr, 1)
		);
		/* As tall with no cards as with them, so the plate never moves when a hand is
		   dealt, folded or shown. */
		min-height: calc(95 * var(--hand-a));
		margin-bottom: calc(-95 * var(--hand-a) * 0.3);
	}
	.hand :global(.card + .card) {
		margin-left: calc(-26 * var(--hand-a));
		transform: rotate(4deg) translateY(calc(2 * var(--hand-a)));
		transform-origin: bottom left;
	}
	.hand :global(.card:first-child:not(:last-child)) {
		transform: rotate(-4deg);
		transform-origin: bottom right;
	}

	/* A pod's shown cards: at least 2 device pixels per card unit so the indices
	   read, fanned tight and cut to a 74 × 50 window (the first card's index, a
	   ten's included, and the second card's corner) so the pod stays small. The
	   query is the `phone` variant's in app.css, a phone held sideways included. */
	@media (max-width: 639px),
		(max-width: 1099px) and (orientation: portrait),
		(max-width: 1099px) and (max-height: 500px) and (orientation: landscape) {
		.seat:not(.me) .hand {
			--k: 0.75;
			--card-min: 2;
			width: calc(74 * var(--hand-a));
			height: calc(50 * var(--hand-a));
			min-height: 0;
			margin: 0;
		}
		.seat:not(.me) .hand :global(.card) {
			transform: none;
		}
		.seat:not(.me) .hand :global(.card + .card) {
			margin-left: calc(-35 * var(--hand-a));
		}
	}
	/* Upright tablets have room for the whole cards. */
	@media (min-width: 640px) and (max-width: 1099px) and (orientation: portrait) {
		.seat:not(.me) .hand {
			--k: 1;
			width: auto;
			height: auto;
		}
		.seat:not(.me) .hand :global(.card + .card) {
			margin-left: calc(-49 * var(--hand-a));
		}
	}
</style>
