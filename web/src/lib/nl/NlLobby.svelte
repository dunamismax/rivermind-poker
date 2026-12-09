<script lang="ts">
	import { resolve } from '$app/paths';
	import { onMount } from 'svelte';
	import PlayingCard from '../components/PlayingCard.svelte';
	import PolicyLinks from '../components/PolicyLinks.svelte';
	import type { ConfigResponse, TableSummary } from '../protocol-v2.ts';
	import { fetchConfig, fetchDrillProgress, fetchInvite } from './api.ts';
	import {
		ALL_DRILLS,
		masteryStatus,
		PRACTICE_SEAT_COUNTS,
		PRACTICE_STACK_BBS,
		type AllDrillId,
		type DrillProgressResponse,
		type PracticeSeatCount,
		type PracticeStackBb
	} from './coach-studio.ts';
	import type { NlConnection } from './connection.svelte.ts';
	import { avatarClass, championLine, seatAvatarClass } from './faces.ts';
	import { preferences } from './preferences.svelte.ts';
	import {
		botNote,
		botsFor,
		buyInLabel,
		FRIEND_NOTE,
		INVITE_CLOSED_NOTE,
		inviteLine,
		inviteShortWeb,
		LOBBY_TAB_KEY,
		LOBBY_TABS,
		lobbyTab,
		lobbyTabKey,
		PLAY_NOW_NOTE,
		PRACTICE_SETUP_NOTE,
		practiceNote,
		PRIVATE_NOTE,
		SETUP_NOTE,
		trainedNote,
		WALLET_RELOAD_HINT,
		type LobbyTab
	} from './lobby.ts';
	import {
		affordableBuyInsForDepth,
		anteChoicesFor,
		anteOptionLabel,
		buyInOptionsForDepth,
		MAX_TABLE_NAME_LENGTH,
		PRIVATE_ACTION_SECONDS,
		PRIVATE_BUY_IN_DEPTHS,
		PRIVATE_TIME_BANK_SECONDS,
		PUBLIC_BUY_IN_DEPTHS
	} from './cash-home.ts';
	import { chips } from './table.ts';
	import { prizeLine, statusLine } from './tournament.ts';
	import LobbyTables from './LobbyTables.svelte';
	import NlReloads from './NlReloads.svelte';
	import NlTournaments from './NlTournaments.svelte';

	let {
		connection,
		message = '',
		invite = null,
		oninvited
	}: {
		connection: NlConnection;
		message?: string;
		/** An invite code from the page's link, for a private table. */
		invite?: string | null;
		/** The invite was used or turned out to be stale. */
		oninvited?: () => void;
	} = $props();

	const balance = $derived(connection.balance);
	let config = $state<ConfigResponse | null>(null);
	let seats = $state(6);
	/** A bot kind, or `none` to leave the other seats for people. */
	let bots = $state('heuristic');
	let privateTable = $state(false);
	let bigBlind = $state(100);
	let maxBuyInBb = $state(100);
	let ante = $state(0);
	let buyInBlinds = $state(100);
	// Private home-game custom setup (P14.1, strictly sent & shown only when `privateTable` is true).
	let customName = $state('');
	let useCustomBlinds = $state(false);
	let customSmallBlind = $state(25);
	let customBigBlind = $state(50);
	let customAnte = $state(0);
	let actionSeconds = $state<number>(20);
	let timeBankSeconds = $state<number>(30);
	let useSeatMix = $state(false);
	let seatMix = $state<(string | null)[]>([null, null, null, null, null, null]);
	let allowRunItTwice = $state(false);
	let allowRabbitHunt = $state(false);

	const effectiveBigBlind = $derived(
		privateTable && useCustomBlinds
			? Math.max(2, Math.min(10_000, Math.floor(customBigBlind || 2)))
			: bigBlind
	);
	const effectiveDepth = $derived(
		privateTable
			? Math.max(40, Math.min(200, Math.floor(maxBuyInBb || 100)))
			: maxBuyInBb === 200
				? 200
				: 100
	);
	const depthChoices = $derived(
		privateTable ? [...PRIVATE_BUY_IN_DEPTHS] : [...PUBLIC_BUY_IN_DEPTHS]
	);
	const buyInChoices = $derived(buyInOptionsForDepth(effectiveDepth));
	const anteChoices = $derived(anteChoicesFor(effectiveBigBlind));
	const affordable = $derived(affordableBuyInsForDepth(effectiveBigBlind, effectiveDepth, balance));
	const seatMixRows = $derived(seatMix.slice(1, seats));

	// Keep public depth clamped to public tiers (100 or 200 BB) when switching back from Private.
	$effect(() => {
		if (!privateTable && maxBuyInBb !== 100 && maxBuyInBb !== 200) {
			maxBuyInBb = 100;
		}
	});
	// Keep standard ante selection valid whenever big blind changes.
	$effect(() => {
		if (!anteChoices.includes(ante)) ante = 0;
	});
	// Keep buy-in blinds inside the depth's affordable choices.
	$effect(() => {
		if (affordable.length && !affordable.includes(buyInBlinds)) buyInBlinds = affordable.at(-1)!;
	});
	// Keep per-seat bot mix length & bot compatibility synced with `seats` and `offered`.
	$effect(() => {
		const targetLen = seats;
		const validKinds = new Set(offered.map((b) => b.kind));
		if (seatMix.length !== targetLen || seatMix[0] !== null) {
			const next: (string | null)[] = Array.from({ length: targetLen }, (_, idx) => {
				if (idx === 0) return null;
				const prev = seatMix[idx] ?? null;
				return prev && validKinds.has(prev) ? prev : null;
			});
			seatMix = next;
		} else if (seatMix.some((k, idx) => idx > 0 && k !== null && !validKinds.has(k))) {
			seatMix = seatMix.map((k, idx) => (idx > 0 && k !== null && validKinds.has(k) ? k : null));
		}
	});
	function toggleSeatMix(enabled: boolean) {
		useSeatMix = enabled;
		if (enabled) {
			const seed = bots === 'none' ? null : bots;
			seatMix = Array.from({ length: seats }, (_, idx) => (idx === 0 ? null : seed));
		}
	}
	/** The form for a table of one's own opens under its button (P6A.1). */
	let setupOpen = $state(false);
	let starting = $state(false);
	let error = $state('');
	/** The table server could not be reached for what it offers: said under the first buttons, whatever tab shows. */
	let loadError = $state('');

	// The three ways to play are tabs under the two one-click buttons (2026-12-09): the
	// lobby had grown to four screens on a phone, with the open tables three screens down.
	// A browser remembers the tab its guest last chose.
	let tab = $state<LobbyTab>('cash');
	function chooseTab(next: LobbyTab) {
		tab = next;
		try {
			localStorage.setItem(LOBBY_TAB_KEY, next);
		} catch {
			// A browser that keeps nothing still changes tabs.
		}
	}
	/** A tab list's keys: the arrows, Home and End move to a tab and show it. */
	function tabKey(event: KeyboardEvent) {
		const next = lobbyTabKey(tab, event.key);
		if (next === null) return;
		event.preventDefault();
		chooseTab(next);
		document.getElementById(`lobby-tab-${next}`)?.focus();
	}

	// Play now: one click to a seat at a real table, any size and any blinds the wallet covers.
	let seating = $state(false);
	let playError = $state('');
	async function playNow() {
		seating = true;
		playError = '';
		try {
			await connection.quickSeat({ seats: null, big_blind: null, buy_in: null });
		} catch (e) {
			playError = `Could not find a seat: ${e instanceof Error ? e.message : String(e)}`;
		} finally {
			seating = false;
		}
	}

	const legend = 'mb-4 block px-1 text-gold text-shadow-ink';
	const fieldLabel = 'field-label mb-4 block text-gold text-shadow-ink';
	// A choice is a radio button hidden behind the kit button that is its face.
	const radio = 'absolute size-px opacity-0';
	const opponent =
		'ui-btn choice w-full cursor-pointer justify-start gap-6 px-4 py-3 text-left whitespace-normal';
	const opponentNote = 'note text-s text-mist text-shadow-none group-has-checked:text-amber-deep';

	let practising = $state(false);
	let practiceError = $state('');
	let practiceSeats = $state<PracticeSeatCount>(2);
	let practiceStackBb = $state<PracticeStackBb>(100);
	let practiceStackChosen = $state(false);
	let drillsOpen = $state(false);
	let drillProgress = $state<DrillProgressResponse | null>(null);
	let drillProgressLoading = $state(false);

	const drillProgressMap = $derived(
		new Map((drillProgress?.drills ?? []).map((entry) => [entry.id, entry.progress]))
	);

	async function loadDrillProgress() {
		if (drillProgressLoading) return;
		drillProgressLoading = true;
		try {
			drillProgress = await fetchDrillProgress();
		} catch {
			// Drills still launch cleanly even before a session cookie exists.
		} finally {
			drillProgressLoading = false;
		}
	}

	function toggleDrills() {
		drillsOpen = !drillsOpen;
		if (drillsOpen && !drillProgress) {
			void loadDrillProgress();
		}
	}

	// Practice (P6.0b, P15.3): with practice chips, whatever the wallet holds. The lobby's
	// second button is one click to a heads-up hand against RiverMind Easy at 100 BB,
	// whatever the Practice tab has chosen; the tab's own buttons play its 2/6/9 seats and
	// 20/40/100/200 BB stacks against the opponent picked there.
	async function practice(bot: string | null = null, chosen = true) {
		practising = true;
		practiceError = '';
		playError = '';
		try {
			await connection.practice(
				bot,
				chosen
					? {
							...(practiceSeats !== 2 ? { seats: practiceSeats } : {}),
							...(practiceStackChosen || practiceStackBb !== 100
								? { stack_bb: practiceStackBb }
								: {})
						}
					: {}
			);
		} catch (e) {
			const text = `Could not start practice: ${e instanceof Error ? e.message : String(e)}`;
			if (chosen) practiceError = text;
			else playError = text;
		} finally {
			practising = false;
		}
	}
	const practiceNow = () => practice(null, false);

	async function startDrill(drill: AllDrillId, supportedSeats: readonly PracticeSeatCount[]) {
		practising = true;
		practiceError = '';
		const seatsForDrill = supportedSeats.includes(practiceSeats) ? practiceSeats : undefined;
		try {
			await connection.practiceSetup({
				kind: 'drill',
				drill,
				...(seatsForDrill !== undefined ? { seats: seatsForDrill } : {})
			});
		} catch (e) {
			practiceError = `Could not start drill: ${e instanceof Error ? e.message : String(e)}`;
		} finally {
			practising = false;
		}
	}

	let invited = $state<TableSummary | null>(null);
	let inviteError = $state('');
	let joining = $state(false);

	/** The trained bots to practise against at the chosen practice table size, easiest up. */
	const trained = $derived(
		(config?.bots ?? []).filter((b) => b.champion && (!b.seats || b.seats.includes(practiceSeats)))
	);
	/** The bots that play a table of the chosen size. */
	const offered = $derived(botsFor(config?.bots ?? [], seats));
	// A bot that does not play the chosen size gives way to RiverMind Easy.
	$effect(() => {
		if (config && bots !== 'none' && !offered.some((b) => b.kind === bots)) {
			bots = offered.find((b) => b.kind === 'heuristic')?.kind ?? offered[0]?.kind ?? 'none';
		}
	});

	onMount(() => {
		try {
			tab = lobbyTab(localStorage.getItem(LOBBY_TAB_KEY));
		} catch {
			// A browser that keeps nothing opens on the cash tables.
		}
		fetchConfig()
			.then((value) => {
				config = value;
				if (!value.bots.some((b) => b.kind === bots)) bots = value.bots[0]?.kind ?? bots;
			})
			.catch((e: unknown) => {
				loadError = `Could not reach the table server: ${e instanceof Error ? e.message : String(e)}`;
			});
		if (invite) {
			fetchInvite(invite)
				.then((table) => (invited = table))
				.catch((e: unknown) => {
					inviteError = e instanceof Error ? e.message : String(e);
					oninvited?.();
				});
		}
	});

	async function start(event: SubmitEvent) {
		event.preventDefault();
		starting = true;
		error = '';
		try {
			const bb = effectiveBigBlind;
			const resolvedAnte =
				privateTable && useCustomBlinds
					? Math.max(0, Math.min(bb, Math.floor(customAnte || 0)))
					: ante;
			const resolvedSmall =
				privateTable && useCustomBlinds
					? Math.max(
							1,
							Math.min(bb, Math.floor(customSmallBlind || Math.max(1, Math.floor(bb / 2))))
						)
					: null;
			const trimmedName = privateTable ? customName.trim() : '';
			const resolvedSeatBots =
				privateTable && useSeatMix ? [null, ...seatMix.slice(1, seats)] : null;
			await connection.newTable({
				seats,
				bots: resolvedSeatBots ? null : bots === 'none' ? null : bots,
				big_blind: bb,
				buy_in: buyInBlinds * bb,
				private: privateTable,
				...(effectiveDepth !== 100 ? { max_buy_in_bb: effectiveDepth } : {}),
				...(resolvedAnte > 0 ? { ante: resolvedAnte } : {}),
				...(privateTable && trimmedName ? { name: trimmedName } : {}),
				...(privateTable && resolvedSmall !== null ? { small_blind: resolvedSmall } : {}),
				...(privateTable && actionSeconds !== 20 ? { action_seconds: actionSeconds } : {}),
				...(privateTable && timeBankSeconds !== 30 ? { time_bank_seconds: timeBankSeconds } : {}),
				...(resolvedSeatBots ? { seat_bots: resolvedSeatBots } : {}),
				...(privateTable && allowRunItTwice ? { allow_run_it_twice: true } : {}),
				...(privateTable && allowRabbitHunt ? { allow_rabbit_hunt: true } : {})
			});
		} catch (e) {
			error = `Could not start a table: ${e instanceof Error ? e.message : String(e)}`;
		} finally {
			starting = false;
		}
	}

	async function accept(table: TableSummary) {
		joining = true;
		inviteError = '';
		try {
			if (table.tournament) {
				await connection.registerTournament(table.table_id, invite);
				invited = null;
			} else if (table.free_seats + table.bot_seats > 0 || table.hold) {
				await connection.takeSeat(table.table_id, { invite });
			} else {
				await connection.joinWaitlist(table.table_id, invite);
				invited = await fetchInvite(invite ?? '');
				return;
			}
			oninvited?.();
		} catch (e) {
			inviteError = e instanceof Error ? e.message : String(e);
		} finally {
			joining = false;
		}
	}
</script>

<!--
	The order is how soon it deals a hand (2026-12-09, changing P6A.1's): two buttons that
	each deal one in a click, "Play now" at a real table and "Practice vs bots" with practice
	chips, then the three ways to play as tabs, the cash tables first with "Start a table" at
	their head. On one column that is the page's order from the top, under the title; on two
	the title, the wallet and the links stand at the left and the rest at the right. The right
	column spans a last `1fr` row, so its height never pulls the wallet away from the title.
	Whatever answers what the guest just did (an invite they opened, a table that closed)
	stands above it all.
-->
<div
	class="lobby mt-[4vh] grid items-start gap-x-16 gap-y-8 ge-800:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)] ge-800:grid-rows-[auto_auto_1fr] lt-800:mt-4"
>
	<section
		class="hero grid content-start gap-8 ge-800:col-start-1 ge-800:row-start-1"
		aria-labelledby="game-title"
	>
		<!-- Three cards fanned from the bottom centre, the middle one raised in front. -->
		<div
			class="fan flex pt-4 pb-2 pl-6 [--k:1.4] lt-800:justify-center lt-800:pl-0 lt-800:[--k:1] [&>.card]:origin-bottom [&>.card:nth-child(1)]:[transform:rotate(-8deg)] [&>.card:nth-child(2)]:z-1 [&>.card:nth-child(2)]:[transform:translateY(-10px)] [&>.card:nth-child(3)]:[transform:rotate(8deg)] [&>.card:nth-child(n+2)]:-ml-20 lt-800:[&>.card:nth-child(n+2)]:-ml-14"
			aria-hidden="true"
		>
			<PlayingCard card={{ rank: 14, suit: 'spades' }} />
			<PlayingCard card={{ rank: 13, suit: 'hearts' }} />
			<PlayingCard card={null} />
		</div>
		<h2
			id="game-title"
			class="text-xl text-gold text-shadow-title lt-800:text-center lt-800:text-l"
		>
			No-limit hold’em
		</h2>
		<p class="intro text-mist lt-800:text-center lt-800:text-s">
			Play money only: chips can never be bought, sold or cashed out, and have no value. Every bot
			is labelled as a bot.
		</p>
	</section>

	<div
		class="play grid min-w-0 content-start gap-8 ge-800:col-start-2 ge-800:row-span-3 ge-800:row-start-1"
	>
		{#if message}<p class="closed ui-panel px-5 py-3 text-mist" role="status">{message}</p>{/if}
		<!-- First: someone who followed a friend's link came for this, and on a phone anything
		     below the first screen is out of sight. -->
		{#if invited}
			{@const shortNote = inviteShortWeb(invited, balance)}
			<section class="invite ui-gold grid gap-5 px-6 pt-5 pb-6" aria-label="You are invited">
				<h3 class="text-l text-gold text-shadow-ink">You are invited</h3>
				{#if invited.tournament}
					<p>{invited.name} · {statusLine(invited.tournament)}</p>
					<p class="text-s text-mist">{prizeLine(invited.tournament)}</p>
				{:else}
					<p>{inviteLine(invited, chips)}</p>
				{/if}
				{#if invited.waitlist_position !== null}
					<p>You are number {invited.waitlist_position} in line for a seat.</p>
				{:else}
					<button
						type="button"
						class="ui-btn amber"
						disabled={joining || shortNote !== null}
						onclick={() => accept(invited!)}
					>
						{#if invited.tournament}
							{joining ? 'Registering…' : 'Register'}
						{:else}
							{joining
								? 'Seating…'
								: invited.free_seats + invited.bot_seats > 0 || invited.hold
									? 'Take a seat'
									: 'Join the waitlist'}
						{/if}
					</button>
					{#if shortNote}
						<p class="short-chips text-s">{shortNote}</p>
					{/if}
				{/if}
				{#if inviteError}<p class="error text-red-light" role="alert">{inviteError}</p>{/if}
			</section>
		{:else if inviteError}
			<!-- An invite whose table has closed: the lobby is here, and practice one click away. -->
			<section class="invite-closed ui-panel grid gap-5 px-6 pt-5 pb-6" aria-label="Invite closed">
				<p class="error text-red-light" role="alert">{inviteError}</p>
				<p class="text-s text-mist">{INVITE_CLOSED_NOTE}</p>
				<button type="button" class="ui-btn blue" disabled={practising} onclick={practiceNow}>
					{practising ? 'Dealing…' : 'Practice now'}
				</button>
			</section>
		{/if}

		<!-- The page's first and largest controls: each deals a hand in one click. -->
		<section class="quick-play ui-panel grid gap-4 px-7 py-6" aria-labelledby="play-title">
			<h2 id="play-title" class="sr-only">Play now</h2>
			<button
				type="button"
				class="ui-btn amber play-now min-h-32 w-full text-l"
				disabled={seating || practising}
				onclick={playNow}
			>
				{seating ? 'Finding a seat…' : 'Play now'}
			</button>
			<p class="note text-s text-mist">{PLAY_NOW_NOTE}</p>
			<button
				type="button"
				class="ui-btn blue practice-start min-h-28 w-full text-l"
				disabled={practising || seating}
				onclick={practiceNow}
			>
				{practising ? 'Dealing…' : 'Practice vs bots'}
			</button>
			<p class="note text-s text-mist">{practiceNote(config?.practice_stack)}</p>
			{#if playError}<p class="error text-red-light" role="alert">{playError}</p>{/if}
			{#if loadError}<p class="error text-red-light" role="alert">{loadError}</p>{/if}
		</section>

		<!-- Everything else, a tab at a time. Only the tab that shows is in the page, so only
		     its lists are kept fresh. -->
		<div
			class="lobby-tabs grid grid-cols-[repeat(3,1fr)] gap-3"
			role="tablist"
			aria-label="Ways to play"
		>
			{#each LOBBY_TABS as item (item.id)}
				<button
					type="button"
					role="tab"
					id="lobby-tab-{item.id}"
					class="ui-btn choice min-w-0 px-2 whitespace-normal lt-460:text-s"
					aria-selected={tab === item.id}
					aria-controls={tab === item.id ? `lobby-panel-${item.id}` : undefined}
					tabindex={tab === item.id ? 0 : -1}
					onclick={() => chooseTab(item.id)}
					onkeydown={tabKey}
				>
					{item.label}
				</button>
			{/each}
		</div>

		{#if tab === 'cash'}
			<div
				id="lobby-panel-cash"
				class="grid min-w-0 content-start gap-8"
				role="tabpanel"
				aria-labelledby="lobby-tab-cash"
			>
				<section class="setup ui-panel grid gap-4 px-7 py-6" aria-labelledby="setup-title">
					<h2 id="setup-title" class="sr-only">Start a table</h2>
					<!-- The form opens under its button, so that the open tables stay near the top of
			     the tab, as the app's row opens its form. -->
					<button
						type="button"
						class="ui-btn amber setup-open w-full"
						aria-expanded={setupOpen}
						aria-controls="setup-form"
						onclick={() => (setupOpen = !setupOpen)}
					>
						Start a table
					</button>
					<p class="note text-s text-mist">{SETUP_NOTE}</p>
					<!-- A clear way to a table for friends (P6.7a): the same form, made private. -->
					<button
						type="button"
						class="ui-btn friend-open w-full"
						aria-controls="setup-form"
						onclick={() => {
							privateTable = true;
							setupOpen = true;
						}}
					>
						Play with a friend
					</button>
					<p class="note text-s text-mist">{FRIEND_NOTE}</p>
					<form id="setup-form" class="mt-5 grid gap-9" hidden={!setupOpen} onsubmit={start}>
						<fieldset class="min-w-0">
							<legend class={legend}>Seats</legend>
							<div
								class="choices seats grid grid-cols-[repeat(8,1fr)] gap-3 lt-460:grid-cols-[repeat(4,1fr)]"
							>
								{#each config?.seat_counts ?? [2, 3, 4, 5, 6, 7, 8, 9] as count (count)}
									<label class="pick relative block">
										<input
											type="radio"
											class={radio}
											name="seats"
											value={count}
											bind:group={seats}
										/>
										<span class="ui-btn choice w-full cursor-pointer">{count}</span>
									</label>
								{/each}
							</div>
						</fieldset>
						<fieldset class="min-w-0">
							<legend class={legend}>Opponents</legend>
							<div class="choices bots grid gap-4">
								{#each offered as bot (bot.kind)}
									<label class="pick bot group relative block">
										<input
											type="radio"
											class={radio}
											name="bots"
											value={bot.kind}
											bind:group={bots}
										/>
										<span class={opponent}>
											<span
												class="sprite avatar {avatarClass({
													kind: 'bot',
													bot: bot.kind,
													name: ''
												})}"
												aria-hidden="true"
											></span>
											<span class="text grid gap-2 leading-[1.15]">
												<span class="name">{bot.label}</span>
												{#if botNote(bot)}<span class={opponentNote}>
														{botNote(bot)}
													</span>{/if}
											</span>
										</span>
									</label>
								{/each}
								<label class="pick bot group relative block">
									<input type="radio" class={radio} name="bots" value="none" bind:group={bots} />
									<span class={opponent}>
										<span
											class="sprite avatar {seatAvatarClass(
												{ kind: 'human', bot: null, name: 'You' },
												preferences.avatar
											)}"
											aria-hidden="true"
										></span>
										<span class="text grid gap-2 leading-[1.15]">
											<span class="name">No bots</span>
											<span class={opponentNote}>Seats wait for people.</span>
										</span>
									</span>
								</label>
							</div>
							<p class="field-note mt-3 text-s text-haze">
								Bots give up their seats when people want them.
							</p>
						</fieldset>
						<label class="private flex cursor-pointer items-start gap-5 text-paper-shade">
							<input type="checkbox" class="mt-1 size-10 accent-gold" bind:checked={privateTable} />
							<span>
								Private table
								<span class="note block text-s text-mist">{PRIVATE_NOTE}</span>
							</span>
						</label>
						<div class="stakes grid grid-cols-[1fr_1.6fr] gap-6 lt-460:grid-cols-[1fr]">
							{#if !privateTable || !useCustomBlinds}
								<label>
									<span class={fieldLabel}>Blinds</span>
									<select class="ui-field w-full" bind:value={bigBlind}>
										{#each config?.stakes ?? [] as stakes (stakes.big_blind)}
											<option value={stakes.big_blind}>
												{chips(stakes.small_blind)}/{chips(stakes.big_blind)}
											</option>
										{/each}
									</select>
								</label>
							{/if}
							<label class={privateTable && useCustomBlinds ? 'col-span-full' : ''}>
								<span class={fieldLabel}>Buy-in</span>
								<select class="ui-field w-full" bind:value={buyInBlinds}>
									{#each buyInChoices as blinds (blinds)}
										<option value={blinds} disabled={!affordable.includes(blinds)}>
											{buyInLabel(blinds, effectiveBigBlind, chips)}
										</option>
									{/each}
								</select>
							</label>
						</div>
						<div class="depth-ante grid grid-cols-2 gap-6 lt-460:grid-cols-1">
							<label>
								<span class={fieldLabel}>Stack depth</span>
								<select class="ui-field w-full" aria-label="Stack depth" bind:value={maxBuyInBb}>
									{#each depthChoices as depth (depth)}
										<option value={depth}>
											{depth === 100
												? '40–100 BB (Standard)'
												: depth === 200
													? '40–200 BB (Deep)'
													: `40–${depth} BB`}
										</option>
									{/each}
								</select>
							</label>
							{#if !privateTable || !useCustomBlinds}
								<label>
									<span class={fieldLabel}>Ante</span>
									<select class="ui-field w-full" aria-label="Ante" bind:value={ante}>
										{#each anteChoices as value (value)}
											<option {value}>{anteOptionLabel(value, effectiveBigBlind, chips)}</option>
										{/each}
									</select>
								</label>
							{/if}
						</div>
						{#if privateTable}
							<fieldset
								class="private-setup ui-inset grid min-w-0 gap-5 p-5"
								aria-label="Private home-game settings"
							>
								<legend class="px-1 text-gold text-shadow-ink">Home game settings</legend>
								<label class="grid gap-2">
									<span class="text-s text-paper-shade">Custom table name</span>
									<input
										type="text"
										class="ui-field w-full"
										maxlength={MAX_TABLE_NAME_LENGTH}
										placeholder="Optional (e.g. Friday Night Poker)"
										bind:value={customName}
									/>
								</label>
								<label class="flex cursor-pointer items-center gap-3 text-s text-paper-shade">
									<input
										type="checkbox"
										class="size-8 accent-gold"
										bind:checked={useCustomBlinds}
									/>
									<span>Custom blinds &amp; ante</span>
								</label>
								{#if useCustomBlinds}
									<div class="grid grid-cols-3 gap-3 lt-460:grid-cols-1">
										<label class="grid gap-1">
											<span class="text-xs text-paper-shade">Small blind</span>
											<input
												type="number"
												class="ui-field w-full"
												min="1"
												max={effectiveBigBlind}
												step="1"
												bind:value={customSmallBlind}
											/>
										</label>
										<label class="grid gap-1">
											<span class="text-xs text-paper-shade">Big blind</span>
											<input
												type="number"
												class="ui-field w-full"
												min="2"
												max="10000"
												step="1"
												bind:value={customBigBlind}
											/>
										</label>
										<label class="grid gap-1">
											<span class="text-xs text-paper-shade">Custom ante</span>
											<input
												type="number"
												class="ui-field w-full"
												min="0"
												max={effectiveBigBlind}
												step="1"
												bind:value={customAnte}
											/>
										</label>
									</div>
								{/if}
								<div class="grid grid-cols-2 gap-4 lt-460:grid-cols-1">
									<label class="grid gap-1">
										<span class="text-xs text-paper-shade">Action clock</span>
										<select
											class="ui-field w-full"
											aria-label="Action clock"
											bind:value={actionSeconds}
										>
											{#each PRIVATE_ACTION_SECONDS as sec (sec)}
												<option value={sec}>{sec}s{sec === 20 ? ' (default)' : ''}</option>
											{/each}
										</select>
									</label>
									<label class="grid gap-1">
										<span class="text-xs text-paper-shade">Time bank</span>
										<select
											class="ui-field w-full"
											aria-label="Time bank"
											bind:value={timeBankSeconds}
										>
											{#each PRIVATE_TIME_BANK_SECONDS as sec (sec)}
												<option value={sec}>
													{sec === 0 ? 'Off (0s)' : `${sec}s${sec === 30 ? ' (default)' : ''}`}
												</option>
											{/each}
										</select>
									</label>
								</div>
								<div class="grid gap-3 border-t border-deep-slate pt-3">
									<label class="flex cursor-pointer items-center gap-3 text-s text-paper-shade">
										<input
											type="checkbox"
											class="size-8 accent-gold"
											checked={useSeatMix}
											onchange={(e) => toggleSeatMix(e.currentTarget.checked)}
										/>
										<span>Customize bots per seat</span>
									</label>
									{#if useSeatMix}
										<div class="grid grid-cols-2 gap-3 lt-460:grid-cols-1">
											<div
												class="flex items-center justify-between rounded-[6px] border border-deep-slate bg-ink px-3 py-2 text-xs text-gold-light"
											>
												<span>Seat 1</span>
												<span>You (Host)</span>
											</div>
											{#each seatMixRows as chosenBot, idx (idx)}
												<label class="grid gap-1">
													<span class="text-xs text-paper-shade">Seat {idx + 2}</span>
													<select
														class="ui-field w-full text-s"
														aria-label="Seat {idx + 2} bot"
														value={chosenBot ?? ''}
														onchange={(e) => {
															const val = e.currentTarget.value || null;
															seatMix = seatMix.map((item, i) => (i === idx + 1 ? val : item));
														}}
													>
														<option value="">Open seat</option>
														{#each offered as bot (bot.kind)}
															<option value={bot.kind}>{bot.label}</option>
														{/each}
													</select>
												</label>
											{/each}
										</div>
									{/if}
								</div>
								<div
									class="house-rules grid gap-3 border-t border-deep-slate pt-3"
									role="group"
									aria-label="Private house rules"
								>
									<span class="text-xs text-gold-light">
										Opt-in house rules (private tables only)
									</span>
									<label class="flex cursor-pointer items-start gap-3 text-s text-paper-shade">
										<input
											type="checkbox"
											class="mt-1 size-8 accent-gold"
											bind:checked={allowRunItTwice}
										/>
										<span>
											Run It Twice
											<span class="block text-xs text-mist">
												Unanimous two-board all-in runouts (excluded from public leaderboards).
											</span>
										</span>
									</label>
									<label class="flex cursor-pointer items-start gap-3 text-s text-paper-shade">
										<input
											type="checkbox"
											class="mt-1 size-8 accent-gold"
											bind:checked={allowRabbitHunt}
										/>
										<span>
											Rabbit Hunting
											<span class="block text-xs text-mist">
												Reveal the next board street after an uncontested fold (pot unchanged).
											</span>
										</span>
									</label>
								</div>
							</fieldset>
						{/if}
						{#if !affordable.length}
							<p class="short text-mist" role="status">
								Not enough play chips for these blinds. Pick lower blinds, or claim a free daily
								bonus or reload in the wallet panel.
							</p>
						{/if}
						<button
							type="submit"
							class="ui-btn amber start min-h-32 text-l"
							disabled={starting || !config || !affordable.length}
						>
							{starting ? 'Dealing…' : 'Sit down'}
						</button>
					</form>
					{#if error}<p class="error mt-5 text-red-light" role="alert">{error}</p>{/if}
				</section>

				<LobbyTables {connection} {config} {balance} />
			</div>
		{:else if tab === 'practice'}
			<div
				id="lobby-panel-practice"
				class="grid min-w-0 content-start gap-8"
				role="tabpanel"
				aria-labelledby="lobby-tab-practice"
			>
				<section class="practice ui-panel grid gap-4 px-7 py-6" aria-labelledby="practice-title">
					<h2 id="practice-title" class="sr-only">Practice</h2>
					<p class="note text-s text-mist">{PRACTICE_SETUP_NOTE}</p>
					<div
						class="practice-format grid grid-cols-2 gap-3"
						role="group"
						aria-label="Practice table format"
					>
						<label class="grid min-w-0 gap-1">
							<span class="text-xs text-paper-shade">Practice seats</span>
							<select
								class="ui-field min-w-0 w-full text-s"
								name="practice_seats"
								aria-label="Practice seats"
								bind:value={practiceSeats}
							>
								{#each PRACTICE_SEAT_COUNTS as count (count)}
									<option value={count}>
										{count === 2 ? '2 seats (Heads-up)' : `${count} seats`}
									</option>
								{/each}
							</select>
						</label>
						<label class="grid min-w-0 gap-1">
							<span class="text-xs text-paper-shade">Stack depth</span>
							<select
								class="ui-field min-w-0 w-full text-s"
								name="practice_stack_bb"
								aria-label="Practice stack depth"
								bind:value={practiceStackBb}
								onchange={() => (practiceStackChosen = true)}
							>
								{#each PRACTICE_STACK_BBS as depth (depth)}
									<option value={depth}>{depth} BB</option>
								{/each}
							</select>
						</label>
					</div>
					<button
						type="button"
						class="ui-btn blue practice-easy w-full whitespace-normal text-center"
						disabled={practising}
						onclick={() => practice()}
					>
						{practising ? 'Dealing…' : 'Practice vs RiverMind Easy'}
					</button>
					{#each trained as bot (bot.kind)}
						<div class="trained ui-inset grid gap-4 px-5 py-4" role="group" aria-label={bot.label}>
							<div class="flex items-start gap-5">
								<span
									class="sprite avatar {avatarClass({ kind: 'bot', bot: bot.kind, name: '' })}"
									aria-hidden="true"
								></span>
								<p class="note text-s text-mist">
									<strong class="text-gold text-shadow-ink">{bot.label}</strong>
									{trainedNote(bot.kind)}
									{bot.champion ? championLine(bot.champion) : ''}
									<a class="text-gold-light" href={resolve('/bots')}>How it was measured</a>
								</p>
							</div>
							<!-- The label wraps where it must: in a wide system font (DejaVu Sans on Linux)
					     "Practice vs RiverMind Medium" is wider than a 375px phone leaves it. -->
							<button
								type="button"
								class="ui-btn blue practice-trained w-full whitespace-normal text-center"
								disabled={practising}
								onclick={() => practice(bot.kind)}
							>
								Practice vs {bot.label}
							</button>
						</div>
					{/each}
					<button
						type="button"
						class="ui-btn small drills-open w-full"
						aria-expanded={drillsOpen}
						aria-controls="practice-drills"
						onclick={toggleDrills}
					>
						Strategy drills ({ALL_DRILLS.length})
					</button>
					{#if drillsOpen}
						<div
							id="practice-drills"
							class="drills ui-inset grid gap-3 px-5 py-4"
							role="group"
							aria-label="Focused strategy drills"
						>
							<div class="flex flex-wrap items-baseline justify-between gap-2 text-s text-mist">
								<p>
									Practise focused spots with live Coach mode on — practice chips only, never
									touching your wallet.
								</p>
								{#if drillProgress}
									<span class="drill-mastery-summary text-xs text-gold-light">
										{drillProgress.summary.mastered_count}/{ALL_DRILLS.length} mastered · {drillProgress
											.summary.due_count} due · avg {drillProgress.summary.average_mastery}%
									</span>
								{/if}
							</div>
							{#each ALL_DRILLS as item (item.id)}
								{@const prog = drillProgressMap.get(item.id)}
								{@const badge = prog ? masteryStatus(prog) : null}
								<button
									type="button"
									class="ui-btn small blue w-full justify-between gap-3 text-left whitespace-normal"
									data-drill={item.id}
									disabled={practising}
									onclick={() => startDrill(item.id, item.supported_seats)}
								>
									<span class="grid min-w-0 gap-0.5">
										<span class="flex flex-wrap items-center gap-2">
											<span class="text-gold-light">{item.title}</span>
											<span class="text-xs text-paper-shade text-shadow-none">
												{item.supported_seats.join('/')}p · {item.default_stack_bb} BB
											</span>
										</span>
										<span class="text-xs text-mist text-shadow-none">{item.summary}</span>
									</span>
									{#if prog && badge}
										<span class="grid shrink-0 justify-items-end gap-0.5 text-shadow-none">
											<span class={['rounded-[4px] border px-2 py-0.5 text-xs', badge.tone]}>
												{badge.label}
											</span>
											<span class="text-xs text-paper-shade">
												{Math.round(prog.mastery_score)}%
												{#if prog.streak > 0}· {prog.streak} streak{/if}
											</span>
										</span>
									{/if}
								</button>
							{/each}
						</div>
					{/if}
					{#if practiceError}<p class="error text-red-light" role="alert">{practiceError}</p>{/if}
				</section>
			</div>
		{:else}
			<div
				id="lobby-panel-tournaments"
				class="grid min-w-0 content-start gap-8"
				role="tabpanel"
				aria-labelledby="lobby-tab-tournaments"
			>
				<NlTournaments {connection} {config} {balance} />
			</div>
		{/if}
	</div>

	<div class="more grid content-start gap-8 ge-800:col-start-1 ge-800:row-start-2">
		{#if balance !== null}
			<p class="wallet ui-inset grid gap-1 px-6 py-4" role="status" aria-live="polite">
				<span class="label text-mist">Your play chips</span>
				<span class="amount flex items-center gap-5 text-l text-gold text-shadow-ink">
					<span class="sprite chip chip-gold" aria-hidden="true"></span>
					<strong>{balance.toLocaleString('en-US')}</strong>
				</span>
				<span class="hint text-s text-haze">{WALLET_RELOAD_HINT}</span>
			</p>
			<NlReloads {connection} />
		{/if}
		<nav class="links flex flex-wrap gap-4" aria-label="More">
			<a class="ui-btn small" href={resolve('/learn')}>How to play</a>
			<a class="ui-btn small" href={resolve('/hands')}>Your hands</a>
			<a class="ui-btn small" href={resolve('/stats')}>Your stats</a>
			<a class="ui-btn small" href={resolve('/leaderboard')}>Leaderboards</a>
			<a class="ui-btn small" href={resolve('/friends')}>Friends</a>
			<a class="ui-btn small" href={resolve('/clubs')}>Clubs</a>
			<a class="ui-btn small" href={resolve('/rules')}>Rules</a>
			<a class="ui-btn small" href={resolve('/fairness')}>Fair dealing</a>
			<a class="ui-btn small" href={resolve('/bots')}>The bots</a>
			<a class="ui-btn small" href={resolve('/settings')}>Settings</a>
			<a class="ui-btn small" href={resolve('/profile')}>Your profile</a>
		</nav>
		<PolicyLinks inline />
	</div>
</div>
