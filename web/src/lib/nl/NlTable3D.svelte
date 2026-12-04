<script lang="ts">
	// Interactive 3D poker table stage (Phase 12 · D-36).
	// Dynamically imported by NlTable.svelte ONLY when `preferences.tableMode === '3d'`
	// so 2D users download zero Three.js, Rapier, GLB, KTX2, HDR, or audio bytes.
	// Uses pure CSS classes with zero inline style attributes to preserve the strict CSP.
	import { onDestroy, onMount } from 'svelte';
	import type { Card, TableView } from '../protocol-v2.ts';
	import { potLines } from './bet.ts';
	import { botLabel, seatLabel, seatStatus } from './faces.ts';
	import { preferences } from './preferences.svelte.ts';
	import { EMPTY_SEAT_TEXT, emptySeat as emptyAt, nameOf as nameAt } from './table.ts';
	import type { SeatVoice } from './voice.svelte.ts';
	import type { CameraMode, TableScene3D } from './table3d/scene.ts';

	let {
		view,
		now,
		runoutActive = false,
		reactions = {},
		relationFor,
		voiceFor,
		seating = false,
		short = false,
		oncheck,
		onselectSeat,
		onholdSeat,
		onfallback
	}: {
		view: TableView;
		now: number;
		runoutActive?: boolean;
		reactions?: Record<number, { text: string } | undefined>;
		relationFor: (ref: string | null) => string;
		voiceFor: (seat: number, ref: string | null, mine: boolean) => SeatVoice | null;
		seating?: boolean;
		short?: boolean;
		oncheck?: () => void;
		onselectSeat?: (seat: number) => void;
		onholdSeat?: (seat: number) => void;
		onfallback: (reason: string) => void;
	} = $props();

	let canvas = $state<HTMLCanvasElement>();
	let loading = $state(true);
	let contextLost = $state(false);
	let cameraMode = $state<CameraMode>('auto');
	let scene: TableScene3D | null = null;
	let mounted = true;

	const CAMERA_OPTIONS: readonly { mode: CameraMode; label: string }[] = [
		{ mode: 'auto', label: 'Auto' },
		{ mode: 'hero', label: 'Hero' },
		{ mode: 'wide9', label: 'Wide' },
		{ mode: 'showdown', label: 'Low' }
	];

	const mine = $derived(view.you.seat);
	const hand = $derived(view.hand);
	const result = $derived(hand?.result ?? null);
	const nameOf = (seat: number) => nameAt(view, seat);
	const winners = $derived(
		result ? potLines(result, nameOf).map((text, i) => ({ key: i, text })) : []
	);
	const canDoubleClickCheck = $derived(Boolean(view.you.legal?.can_check));
	const boardCards = $derived(hand?.board ?? []);

	const RANK_WORD: Record<number, string> = {
		11: 'J',
		12: 'Q',
		13: 'K',
		14: 'A'
	};
	const cardText = (card: Card) => `${RANK_WORD[card.rank] ?? card.rank} of ${card.suit}`;

	onMount(() => {
		if (!canvas) return;
		let activeScene: TableScene3D | null = null;
		void (async () => {
			try {
				const mod = await import('./table3d/scene.ts');
				if (!mounted || !canvas) return;
				activeScene = new mod.TableScene3D(canvas, {
					onReady: () => {
						loading = false;
					},
					onFallback: (reason) => {
						loading = false;
						onfallback(reason);
					},
					onContextLost: (lost) => {
						contextLost = lost;
					},
					onCheck: () => oncheck?.(),
					onSelectSeat: (seat) => onselectSeat?.(seat),
					onHoldSeat: (seat) => onholdSeat?.(seat)
				});
				scene = activeScene;
				mod.registerScene3DDiagnostics(activeScene);
				await activeScene.init();
				if (!mounted) {
					mod.registerScene3DDiagnostics(null);
					activeScene.dispose();
					return;
				}
				activeScene.sync({
					view,
					back: preferences.back,
					motion: preferences.motion,
					sound: preferences.sound,
					now,
					runoutActive,
					reactions,
					relationFor,
					voiceFor,
					cameraMode
				});
			} catch (err) {
				if (!mounted) return;
				loading = false;
				onfallback(err instanceof Error ? err.message : '3D renderer failed to start.');
			}
		})();

		return () => {
			mounted = false;
			if (activeScene) {
				activeScene.dispose();
				activeScene = null;
			}
			scene = null;
			if (typeof window !== 'undefined') {
				(window as unknown as { rivermind3d?: () => null }).rivermind3d = () => null;
			}
		};
	});

	onDestroy(() => {
		mounted = false;
		scene?.dispose();
		scene = null;
	});

	$effect(() => {
		// Re-sync whenever table state, preferences, timer tick, reactions, or camera override changes.
		const currentScene = scene;
		const payload = {
			view,
			back: preferences.back,
			motion: preferences.motion,
			sound: preferences.sound,
			now,
			runoutActive,
			reactions,
			relationFor,
			voiceFor,
			cameraMode
		};
		currentScene?.sync(payload);
	});
</script>

<div
	class="stage-3d relative h-full w-full overflow-hidden rounded-[14px] bg-ink [box-shadow:0_0_0_1px_var(--edge),var(--elevation-3)]"
	data-mode="3d"
	data-loading={loading ? 'true' : 'false'}
>
	<canvas
		class="block h-full w-full cursor-pointer touch-manipulation"
		aria-label="Interactive 3D poker table"
		bind:this={canvas}
	></canvas>

	<!-- Unobtrusive CSP-safe 3D table HUD: pot, showdown winners, and camera presets. -->
	<div
		class="pointer-events-none absolute inset-x-3 top-3 z-2 flex flex-wrap items-start justify-between gap-3"
	>
		<div class="grid gap-1">
			{#if hand && !result}
				<div
					class="pot-pill inline-flex items-center gap-2 rounded-full bg-[rgb(12_13_21/0.86)] px-4 py-1 text-s text-gold-light [box-shadow:0_0_0_1px_var(--edge)]"
				>
					<span class="sprite pot-pile size-6" aria-hidden="true"></span>
					<span class="pot">Pot {hand.pot}</span>
				</div>
			{/if}
			{#if winners.length > 0}
				<div
					class="result rounded-[10px] bg-[rgb(12_13_21/0.92)] px-4 py-2 text-s text-gold [box-shadow:0_0_0_1px_var(--color-gold)]"
					role="status"
				>
					{#each winners as line (line.key)}<div>{line.text}</div>{/each}
				</div>
			{/if}
		</div>

		<div
			class="pointer-events-auto flex items-center gap-1 rounded-[10px] bg-[rgb(12_13_21/0.82)] p-1 [box-shadow:0_0_0_1px_var(--edge)]"
			role="group"
			aria-label="3D camera view"
		>
			{#each CAMERA_OPTIONS as opt (opt.mode)}
				<button
					type="button"
					class={[
						'rounded-[6px] px-2 py-1 text-xs transition-colors',
						cameraMode === opt.mode
							? 'bg-gold text-ink'
							: 'text-paper-shade hover:bg-slate hover:text-paper'
					]}
					aria-pressed={cameraMode === opt.mode}
					onclick={() => (cameraMode = opt.mode)}
				>
					{opt.label}
				</button>
			{/each}
		</div>
	</div>

	{#if canDoubleClickCheck && !loading}
		<div
			class="pointer-events-none absolute bottom-3 left-3 z-2 rounded-full bg-[rgb(12_13_21/0.78)] px-3 py-1 text-xs text-paper-shade phone:hidden"
			aria-hidden="true"
		>
			Double-click felt to check · Hover cards to peek
		</div>
	{/if}

	{#if loading}
		<div
			class="absolute inset-0 z-3 grid place-items-center bg-[rgb(10_12_17/0.84)] text-m text-gold-light"
			role="status"
		>
			Loading 3D cardroom…
		</div>
	{/if}

	{#if contextLost}
		<div
			class="absolute inset-0 z-3 grid place-items-center bg-[rgb(10_12_17/0.88)] text-m text-gold-light"
			role="status"
		>
			Restoring 3D graphics…
		</div>
	{/if}

	<!-- Keyboard & screen-reader accessible mirror of board cards, seats, honest Bot labels (D-7),
	     player safety menus, and empty-seat holds so 3D mode maintains full WCAG 2.2 AA parity. -->
	<div class="sr-only">
		<div role="group" aria-label="Board">
			{#if boardCards.length === 0}
				No community cards dealt yet.
			{:else}
				{#each boardCards as card, i (i)}
					<span>{cardText(card)}</span>
				{/each}
			{/if}
		</div>
		{#each view.seats as info, seat (seat)}
			{#if info}
				<div
					class="seat"
					class:me={seat === mine}
					class:acting={hand !== null && result === null && view.turn?.seat === seat}
					role="group"
					aria-label={seatLabel(info, seat === mine)}
					data-seat={info.seat}
				>
					<span class="name">{info.name}</span>
					<span>{info.stack} chips</span>
					{#if info.bet > 0 && !result}<span>Bet {info.bet}</span>{/if}
					{#if info.kind === 'bot'}
						<span class="bot">Bot · {botLabel(info.bot)}</span>
					{/if}
					{#if seatStatus(info)}<span>{seatStatus(info)}</span>{/if}
					{#if info.cards}
						{#each info.cards as card, idx (idx)}
							<span>{cardText(card)}</span>
						{/each}
					{:else if info.has_cards}
						<span>Two face-down cards</span>
					{/if}
					{#if info.kind === 'human' && seat !== mine && onselectSeat}
						<button
							type="button"
							aria-haspopup="dialog"
							aria-label="{info.name}: mute, block or report"
							onclick={() => onselectSeat(seat)}
						>
							{info.name}
						</button>
					{/if}
				</div>
			{:else if emptyAt(view, seat) === 'open' && onholdSeat}
				<button type="button" disabled={seating || short} onclick={() => onholdSeat(seat)}>
					{EMPTY_SEAT_TEXT.open}, seat {seat + 1}
				</button>
			{/if}
		{/each}
	</div>
</div>
