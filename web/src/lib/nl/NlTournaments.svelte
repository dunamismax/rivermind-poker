<script lang="ts">
	// Sit & Go, multi-table and scheduled play-money tournaments in the lobby (P11.6, P16.1, P16.2):
	// active events, upcoming recurring daily/weekly MTTs with live countdowns, and a form
	// with structure presets, Big-Blind Ante (BBA), late registration, re-entry, add-on, and
	// Progressive Knockout (PKO) play-chip bounties. Strictly play money only (D-1).
	import { onDestroy } from 'svelte';
	import { resolve } from '$app/paths';
	import type { ConfigResponse, TableSummary } from '../protocol-v2.ts';
	import {
		createScheduledTournament,
		deleteScheduledTournament,
		fetchTournamentHistory,
		listScheduledTournaments,
		listTournaments,
		startTournament,
		unregisterTournament
	} from './api.ts';
	import type { NlConnection } from './connection.svelte.ts';
	import { botsFor, inviteLink as inviteLinkFor } from './lobby.ts';
	import {
		buyInChoice,
		canStart,
		countdownText,
		fieldChoice,
		lobbyAction,
		MTT_BOTS,
		prizeLine,
		recurrenceLabel,
		SHOOTOUT_FIELDS,
		speedChoice,
		statusLine,
		STRUCTURE_PRESETS,
		structureLabel,
		TOURNAMENT_FILL_NOTE,
		TOURNAMENT_NOTE,
		trophiesLine,
		type AnteMode,
		type ScheduledRecurrence,
		type ScheduledTournamentView,
		type TournamentStructure
	} from './tournament.ts';

	let {
		connection,
		config,
		balance = null
	}: {
		connection: NlConnection;
		config: ConfigResponse | null;
		balance?: number | null;
	} = $props();

	const REFRESH_MS = 4000;
	let list = $state<TableSummary[] | null>(null);
	let scheduled = $state<ScheduledTournamentView[] | null>(null);
	let busy = $state<string | null>(null);
	let error = $state('');
	let open = $state(false);
	let schedOpen = $state(false);

	// New tournament form state
	let kind = $state<'sng' | 'mtt'>('sng');
	let structure = $state<TournamentStructure>('turbo');
	let seats = $state(6);
	let field = $state(12);
	let buyIn = $state(0);
	let levelSeconds = $state(180);
	let bots = $state('heuristic');
	let privateGame = $state(false);
	let anteMode = $state<AnteMode>('classic');
	let lateRegLevels = $state(0);
	let reentryAllowed = $state(false);
	let addonAllowed = $state(false);
	let breakEveryLevels = $state(0);
	let pko = $state(false);

	// Schedule MTT form state
	let schedName = $state('');
	let schedRecurrence = $state<ScheduledRecurrence>('daily');
	let schedMinutesFromNow = $state(60);
	let schedStructure = $state<TournamentStructure>('turbo');
	let schedField = $state(12);
	let schedSeats = $state(6);
	let schedBuyIn = $state(0);
	let schedBba = $state(true);
	let schedPko = $state(false);
	let schedLateReg = $state(2);

	const MTT_SEATS = [6, 9];

	$effect(() => {
		if (structure === 'shootout') {
			if (seats !== 2) seats = 2;
		} else if (kind === 'mtt' && !MTT_SEATS.includes(seats)) {
			seats = 9;
		}
	});
	$effect(() => {
		if (kind === 'mtt') {
			const allowed = structure === 'shootout' ? SHOOTOUT_FIELDS : fields;
			if (!allowed.includes(field)) field = allowed[0] ?? 12;
		}
	});
	$effect(() => {
		if (buyIn <= 0 && pko) pko = false;
	});
	$effect(() => {
		if (schedBuyIn <= 0 && schedPko) schedPko = false;
	});
	$effect(() => {
		if (schedStructure === 'shootout') {
			if (schedSeats !== 2) schedSeats = 2;
			if (!SHOOTOUT_FIELDS.includes(schedField)) schedField = 8;
		} else {
			if (!MTT_SEATS.includes(schedSeats)) schedSeats = 6;
			if (!fields.includes(schedField)) schedField = 12;
		}
	});

	const buyIns = $derived(config?.tournament_buy_ins ?? [0, 1000, 5000, 10000]);
	const speeds = $derived.by(() => {
		const base = config?.tournament_level_seconds ?? [180, 300];
		return base.includes(90) ? base : [90, ...base];
	});
	const seatChoices = $derived(
		structure === 'shootout'
			? [2]
			: kind === 'mtt'
				? MTT_SEATS
				: (config?.seat_counts ?? [2, 3, 4, 5, 6, 7, 8, 9])
	);
	const fields = $derived(config?.tournament_fields ?? [12, 18, 27, 36]);
	const activeFields = $derived(structure === 'shootout' ? SHOOTOUT_FIELDS : fields);
	const schedFields = $derived(schedStructure === 'shootout' ? SHOOTOUT_FIELDS : fields);
	const offered = $derived(
		botsFor(config?.bots ?? [], seats).filter((b) => kind === 'sng' || MTT_BOTS.has(b.kind))
	);
	$effect(() => {
		if (config && bots !== 'none' && !offered.some((b) => b.kind === bots)) {
			bots = offered.find((b) => b.kind === 'heuristic')?.kind ?? offered[0]?.kind ?? 'none';
		}
	});

	function selectStructure(next: TournamentStructure) {
		structure = next;
		const preset = STRUCTURE_PRESETS.find((p) => p.id === next);
		if (preset) {
			levelSeconds = preset.levelSeconds;
			if (preset.fixedSeats !== undefined) seats = preset.fixedSeats;
		}
	}

	/** Live 1-second clock for scheduled MTT registration countdowns. */
	let now = $state(Date.now() / 1000);
	const clockTimer = setInterval(() => {
		now = Date.now() / 1000;
	}, 1000);
	onDestroy(() => clearInterval(clockTimer));

	/** The player's record (profile trophies), read once with the list. */
	let record = $state<string | null>(null);
	$effect(() => {
		fetchTournamentHistory()
			.then((h) => (record = trophiesLine(h.trophies)))
			.catch(() => {
				// The record is a nicety; the list says what went wrong.
			});
	});

	async function refresh(): Promise<void> {
		try {
			const [activeList, schedList] = await Promise.all([
				listTournaments(),
				listScheduledTournaments().catch(() => null)
			]);
			list = activeList;
			if (schedList !== null) scheduled = schedList;
			// An MTT the player registered for has started: take them to their table.
			const started = activeList.find(
				(t) =>
					t.tournament?.kind === 'mtt' &&
					t.tournament.status === 'running' &&
					t.tournament.your_table
			);
			if (started && connection.tableId === null) connection.watch(started.tournament!.your_table!);
		} catch (e) {
			error = `Could not load the tournaments: ${e instanceof Error ? e.message : String(e)}`;
		}
	}

	$effect(() => {
		void refresh();
		const timer = setInterval(() => {
			if (!document.hidden) void refresh();
		}, REFRESH_MS);
		return () => clearInterval(timer);
	});

	async function run(key: string, task: () => Promise<unknown>): Promise<void> {
		busy = key;
		error = '';
		try {
			await task();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
			void refresh();
		}
	}

	let copiedInvite = $state<string | null>(null);

	async function copyInvite(tableId: string, link: string): Promise<void> {
		try {
			await navigator.clipboard.writeText(link);
			copiedInvite = tableId;
			setTimeout(() => {
				if (copiedInvite === tableId) copiedInvite = null;
			}, 2000);
		} catch {
			// The field shows the link to copy by hand.
		}
	}

	function create(event: SubmitEvent): void {
		event.preventDefault();
		void run('create', async () => {
			await connection.newTournament({
				seats,
				buy_in: buyIn,
				level_seconds: levelSeconds,
				bots: bots === 'none' ? null : bots,
				private: privateGame,
				kind,
				field: kind === 'mtt' ? field : null,
				structure,
				ante_mode: anteMode,
				...(breakEveryLevels > 0 ? { break_every_levels: breakEveryLevels } : {}),
				...(lateRegLevels > 0 ? { late_reg_levels: lateRegLevels } : {}),
				...(reentryAllowed ? { reentry_allowed: true } : {}),
				...(addonAllowed ? { addon_allowed: true } : {}),
				...(pko && buyIn > 0 ? { pko: true } : {})
			});
			open = false;
		});
	}

	function createSchedule(event: SubmitEvent): void {
		event.preventDefault();
		const trimmed = schedName.trim();
		if (trimmed.length < 3) {
			error = 'Scheduled tournament name must be at least 3 characters.';
			return;
		}
		const preset = STRUCTURE_PRESETS.find((p) => p.id === schedStructure);
		void run('schedule', async () => {
			await createScheduledTournament({
				name: trimmed,
				recurrence: schedRecurrence,
				next_start_at: Math.floor(Date.now() / 1000) + Math.max(5, schedMinutesFromNow) * 60,
				seats: schedSeats,
				field: schedField,
				buy_in: schedBuyIn,
				level_seconds: preset?.levelSeconds ?? 180,
				structure: schedStructure,
				ante_mode: schedBba ? 'bba' : 'classic',
				bots: 'heuristic',
				late_reg_levels: schedLateReg,
				pko: schedPko && schedBuyIn > 0
			});
			schedName = '';
			schedOpen = false;
		});
	}

	const fieldLabel = 'field-label mb-3 block text-gold text-shadow-ink';
	const pill = 'inline-flex items-center rounded-[4px] border px-2 text-xs whitespace-nowrap';
</script>

<section
	class="tournaments ui-panel grid min-w-0 gap-5 px-7 pt-6 pb-7"
	aria-labelledby="tournaments-title"
>
	<!-- Wraps in wider system fonts (DejaVu Sans on Linux) where "Tournaments" + "New tournament" exceeds 375px. -->
	<div class="head flex flex-wrap items-center justify-between gap-x-6 gap-y-4">
		<h2 id="tournaments-title" class="text-l text-gold text-shadow-ink">Tournaments</h2>
		<div class="flex flex-wrap items-center gap-3">
			<a class="ui-btn small no-underline" href={resolve('/tournaments')}>All</a>
			<button
				type="button"
				class="ui-btn amber tournament-open min-h-24 px-9 lt-460:px-5"
				aria-expanded={open}
				aria-controls="tournament-form"
				onclick={() => (open = !open)}
			>
				New tournament
			</button>
		</div>
	</div>
	<p class="hint text-s text-mist">{TOURNAMENT_NOTE}</p>
	{#if record}<p class="record text-s text-gold-light">{record}</p>{/if}

	<form id="tournament-form" class="grid gap-6" hidden={!open} onsubmit={create}>
		<div class="grid grid-cols-2 gap-6 lt-460:grid-cols-1">
			<label>
				<span class={fieldLabel}>Kind</span>
				<select class="ui-field w-full" name="kind" bind:value={kind}>
					<option value="sng">Sit &amp; Go · one table</option>
					<option value="mtt">Multi-table</option>
				</select>
			</label>
			<label>
				<span class={fieldLabel}>Structure</span>
				<select
					class="ui-field w-full"
					name="structure"
					value={structure}
					onchange={(e) => selectStructure(e.currentTarget.value as TournamentStructure)}
				>
					{#each STRUCTURE_PRESETS as preset (preset.id)}
						<option value={preset.id}>{preset.label} · {preset.note}</option>
					{/each}
				</select>
			</label>
			{#if kind === 'mtt'}
				<label>
					<span class={fieldLabel}>Players</span>
					<select class="ui-field w-full" name="field" bind:value={field}>
						{#each activeFields as players (players)}
							<option value={players}>{fieldChoice(players, seats)}</option>
						{/each}
					</select>
				</label>
			{/if}
			<label>
				<span class={fieldLabel}>{kind === 'mtt' ? 'Seats a table' : 'Seats'}</span>
				<select
					class="ui-field w-full"
					name="seats"
					disabled={structure === 'shootout'}
					bind:value={seats}
				>
					{#each seatChoices as count (count)}
						<option value={count}>{count}</option>
					{/each}
				</select>
			</label>
			<label>
				<span class={fieldLabel}>Buy-in</span>
				<select class="ui-field w-full" name="buy_in" bind:value={buyIn}>
					{#each buyIns as chips (chips)}
						<option value={chips} disabled={balance !== null && chips > balance}>
							{buyInChoice(chips)}
						</option>
					{/each}
				</select>
			</label>
			<label>
				<span class={fieldLabel}>Speed</span>
				<select class="ui-field w-full" name="level_seconds" bind:value={levelSeconds}>
					{#each speeds as seconds (seconds)}
						<option value={seconds}>{speedChoice(seconds)}</option>
					{/each}
				</select>
			</label>
			<label>
				<span class={fieldLabel}>Empty seats at an early start</span>
				<select class="ui-field w-full" name="bots" bind:value={bots}>
					{#each offered as bot (bot.kind)}
						<option value={bot.kind}>{bot.label}</option>
					{/each}
					<option value="none">Wait for people</option>
				</select>
			</label>
			<label>
				<span class={fieldLabel}>Late registration</span>
				<select class="ui-field w-full" name="late_reg_levels" bind:value={lateRegLevels}>
					<option value={0}>Off</option>
					<option value={2}>First 2 levels</option>
					<option value={3}>First 3 levels</option>
					<option value={4}>First 4 levels</option>
					<option value={6}>First 6 levels</option>
				</select>
			</label>
			<label>
				<span class={fieldLabel}>Synchronized breaks</span>
				<select class="ui-field w-full" name="break_every_levels" bind:value={breakEveryLevels}>
					<option value={0}>Off</option>
					<option value={4}>5-min break every 4 levels</option>
					<option value={6}>5-min break every 6 levels</option>
				</select>
			</label>
		</div>

		<div class="grid grid-cols-2 gap-4 lt-460:grid-cols-1">
			<label class="flex cursor-pointer items-start gap-4 text-paper-shade">
				<input
					type="checkbox"
					class="mt-1 size-9 accent-gold"
					checked={anteMode === 'bba'}
					onchange={(e) => (anteMode = e.currentTarget.checked ? 'bba' : 'classic')}
				/>
				<span>
					Big-Blind Ante (BBA)
					<span class="block text-xs text-mist">Big blind posts one ante for the table.</span>
				</span>
			</label>
			<label class="flex cursor-pointer items-start gap-4 text-paper-shade">
				<input
					type="checkbox"
					class="mt-1 size-9 accent-gold"
					disabled={buyIn <= 0}
					bind:checked={pko}
				/>
				<span>
					PKO Bounty
					<span class="block text-xs text-mist">
						{buyIn > 0
							? '50% prize pool / 50% progressive play-chip bounty.'
							: 'Pick a play-chip entry to enable PKO bounties.'}
					</span>
				</span>
			</label>
			<label class="flex cursor-pointer items-start gap-4 text-paper-shade">
				<input type="checkbox" class="mt-1 size-9 accent-gold" bind:checked={reentryAllowed} />
				<span>
					Allow re-entry
					<span class="block text-xs text-mist">1 play-chip re-entry during early levels.</span>
				</span>
			</label>
			<label class="flex cursor-pointer items-start gap-4 text-paper-shade">
				<input type="checkbox" class="mt-1 size-9 accent-gold" bind:checked={addonAllowed} />
				<span>
					Allow add-on
					<span class="block text-xs text-mist">
						1 play-chip add-on during early levels or break.
					</span>
				</span>
			</label>
		</div>

		<p class="text-s text-haze">{TOURNAMENT_FILL_NOTE}</p>
		<label class="private flex cursor-pointer items-start gap-5 text-paper-shade">
			<input type="checkbox" class="mt-1 size-10 accent-gold" bind:checked={privateGame} />
			<span>
				Private
				<span class="note block text-s text-mist">Unlisted; friends join with its link.</span>
			</span>
		</label>
		<button type="submit" class="ui-btn amber create min-h-28" disabled={busy !== null || !config}>
			{busy === 'create' ? 'Making it…' : 'Make it and take a seat'}
		</button>
	</form>

	{#if list === null}
		<p class="text-s text-haze">Loading…</p>
	{:else if !list.length}
		<p class="empty text-s text-haze">No tournaments right now: make one.</p>
	{:else}
		<ul class="list grid gap-4">
			{#each list as t (t.table_id)}
				{@const info = t.tournament!}
				{@const action = lobbyAction(t)}
				{@const inviteCode =
					info.kind === 'mtt' && info.status === 'registering'
						? (connection.privateTournamentInvites[t.table_id] ?? null)
						: null}
				<li class="tournament ui-inset grid gap-3 px-5 py-4" data-table={t.table_id}>
					<p class="name text-gold-light">
						{t.name}{#if t.private}<span class="tag ml-4 bg-gold px-3 text-s text-ink">
								Private
							</span>{/if}
					</p>
					<p class="status text-s text-mist">{statusLine(info)}</p>
					<p class="prize text-s text-mist">{prizeLine(info)}</p>
					{#if inviteCode}
						{@const link = inviteLinkFor(location.origin, inviteCode)}
						<div
							class="mtt-invite flex flex-wrap items-center gap-3"
							role="group"
							aria-label="Tournament invite link"
						>
							<label class="min-w-0 flex-[1_1_220px]">
								<span class="sr-only">Tournament invite link</span>
								<input
									class="ui-field w-full"
									type="text"
									readonly
									value={link}
									onfocus={(e) => e.currentTarget.select()}
								/>
							</label>
							<button
								type="button"
								class="ui-btn small amber"
								onclick={() => copyInvite(t.table_id, link)}
							>
								{copiedInvite === t.table_id ? 'Copied' : 'Copy'}
							</button>
							<span class="text-s text-green-light">
								This private tournament is not listed: anyone with the link can join.
							</span>
						</div>
					{/if}
					<div class="flex flex-wrap gap-3">
						{#if action === 'register'}
							<button
								type="button"
								class="ui-btn small amber register"
								disabled={busy !== null || (balance !== null && info.buy_in > balance)}
								onclick={() => run(t.table_id, () => connection.registerTournament(t.table_id))}
							>
								{info.buy_in ? `Register · ${buyInChoice(info.buy_in)}` : 'Register · free'}
							</button>
						{:else if action === 'registered'}
							<span class="registered text-s text-green-light">
								Registered: your table opens at the start
							</span>
						{:else if info.kind !== 'mtt' || info.your_table || info.table_ids?.length}
							<button
								type="button"
								class="ui-btn small open-table"
								onclick={() =>
									connection.watch(info.your_table ?? info.table_ids?.[0] ?? t.table_id)}
							>
								{action === 'open' ? 'Open the table' : 'Watch'}
							</button>
						{/if}
						<a
							class="ui-btn small blue open-lobby no-underline"
							href={resolve('/tournaments/[id]', { id: t.table_id })}
						>
							Lobby
						</a>
						{#if t.seated && info.status === 'registering'}
							{#if canStart(info)}
								<button
									type="button"
									class="ui-btn small blue start-now"
									disabled={busy !== null}
									onclick={() => run(`start:${t.table_id}`, () => startTournament(t.table_id))}
								>
									Start now
								</button>
							{/if}
							<button
								type="button"
								class="ui-btn small unregister"
								disabled={busy !== null}
								onclick={() =>
									run(`leave:${t.table_id}`, async () => {
										await unregisterTournament(t.table_id);
										connection.clearPrivateTournamentInvite(t.table_id);
										await connection.refreshBalance();
									})}
							>
								Unregister
							</button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	{/if}

	<!-- Scheduled / recurring play-money MTTs (P16.2) -->
	<div
		class="scheduled-mtts grid min-w-0 gap-4 border-t-2 border-deep-slate pt-5"
		aria-labelledby="scheduled-mtts-title"
		data-scheduled-mtts
	>
		<div class="flex flex-wrap items-center justify-between gap-3">
			<h3 id="scheduled-mtts-title" class="text-m text-gold text-shadow-ink">
				Scheduled play-money MTTs
			</h3>
			<button
				type="button"
				class="ui-btn small schedule-open"
				aria-expanded={schedOpen}
				aria-controls="schedule-mtt-form"
				onclick={() => (schedOpen = !schedOpen)}
			>
				{schedOpen ? 'Close scheduler' : 'Schedule MTT'}
			</button>
		</div>

		{#if schedOpen}
			<form id="schedule-mtt-form" class="ui-inset grid gap-4 p-4" onsubmit={createSchedule}>
				<div class="grid grid-cols-2 gap-4 lt-460:grid-cols-1">
					<label>
						<span class={fieldLabel}>Event name</span>
						<input
							class="ui-field w-full"
							type="text"
							maxlength="64"
							placeholder="Nightly Play-Chip Turbo"
							bind:value={schedName}
						/>
					</label>
					<label>
						<span class={fieldLabel}>Recurrence</span>
						<select class="ui-field w-full" bind:value={schedRecurrence}>
							<option value="daily">Daily</option>
							<option value="weekly">Weekly</option>
							<option value="once">One-time</option>
						</select>
					</label>
					<label>
						<span class={fieldLabel}>Starts in</span>
						<select class="ui-field w-full" bind:value={schedMinutesFromNow}>
							<option value={15}>15 minutes</option>
							<option value={30}>30 minutes</option>
							<option value={60}>1 hour</option>
							<option value={180}>3 hours</option>
						</select>
					</label>
					<label>
						<span class={fieldLabel}>Schedule structure</span>
						<select class="ui-field w-full" bind:value={schedStructure}>
							{#each STRUCTURE_PRESETS as preset (preset.id)}
								<option value={preset.id}>{preset.label}</option>
							{/each}
						</select>
					</label>
					<label>
						<span class={fieldLabel}>Field size</span>
						<select class="ui-field w-full" bind:value={schedField}>
							{#each schedFields as players (players)}
								<option value={players}>{fieldChoice(players, schedSeats)}</option>
							{/each}
						</select>
					</label>
					<label>
						<span class={fieldLabel}>Entry</span>
						<select class="ui-field w-full" bind:value={schedBuyIn}>
							{#each buyIns as chips (chips)}
								<option value={chips}>{buyInChoice(chips)}</option>
							{/each}
						</select>
					</label>
				</div>
				<div class="flex flex-wrap gap-5 text-s text-paper-shade">
					<label class="flex cursor-pointer items-center gap-2">
						<input type="checkbox" class="size-8 accent-gold" bind:checked={schedBba} />
						<span>Big-Blind Ante</span>
					</label>
					<label class="flex cursor-pointer items-center gap-2">
						<input
							type="checkbox"
							class="size-8 accent-gold"
							disabled={schedBuyIn <= 0}
							bind:checked={schedPko}
						/>
						<span>PKO Bounty</span>
					</label>
				</div>
				<button type="submit" class="ui-btn small amber" disabled={busy !== null}>
					{busy === 'schedule' ? 'Scheduling…' : 'Save scheduled MTT'}
				</button>
			</form>
		{/if}

		{#if scheduled === null}
			<p class="text-s text-haze">Loading schedule…</p>
		{:else if scheduled.length === 0}
			<p class="text-s text-haze">No upcoming scheduled tournaments yet.</p>
		{:else}
			<ul class="grid gap-3">
				{#each scheduled as item (item.id)}
					{@const rem = Math.max(0, Math.round(item.next_start_at - now))}
					<li class="ui-inset grid gap-2 px-5 py-4" data-scheduled-id={item.id}>
						<div class="flex flex-wrap items-center justify-between gap-2">
							<div class="flex flex-wrap items-center gap-2">
								<span class="text-gold-light">{item.name}</span>
								<span class="{pill} border-slate bg-ink text-paper-shade">
									{recurrenceLabel(item.recurrence)}
								</span>
								<span class="{pill} border-slate bg-ink text-gold-light">
									{structureLabel(item.structure)}
								</span>
								{#if item.ante_mode === 'bba'}
									<span class="{pill} border-blue-light bg-blue-deep text-blue-light">BBA</span>
								{/if}
								{#if item.pko}
									<span class="{pill} border-gold bg-amber-deep text-gold-light">PKO</span>
								{/if}
							</div>
							<span class="text-s text-gold-light" data-scheduled-countdown aria-live="off">
								Starts in {countdownText(rem)}
							</span>
						</div>
						<p class="text-s text-mist">
							{buyInChoice(item.buy_in)} · {item.field} players ({item.seats}-max)
							{#if item.late_reg_levels > 0}
								· Late reg {item.late_reg_levels} lvls
							{/if}
							{#if item.reentry_allowed}
								· Re-entry
							{/if}
							{#if item.addon_allowed}
								· Add-on
							{/if}
							{#if item.active_tournament_id}
								· {item.registered_count} registered
							{/if}
						</p>
						<div class="flex flex-wrap items-center gap-3">
							{#if item.active_tournament_id}
								{#if item.registered}
									<span class="text-s text-green-light">Registered</span>
									<button
										type="button"
										class="ui-btn small unregister"
										disabled={busy !== null}
										onclick={() =>
											run(`sched-leave:${item.id}`, async () => {
												await unregisterTournament(item.active_tournament_id!);
												await connection.refreshBalance();
											})}
									>
										Unregister
									</button>
								{:else}
									<button
										type="button"
										class="ui-btn small amber register"
										disabled={busy !== null || (balance !== null && item.buy_in > balance)}
										onclick={() =>
											run(`sched-reg:${item.id}`, () =>
												connection.registerTournament(item.active_tournament_id!)
											)}
									>
										{item.buy_in ? `Register · ${buyInChoice(item.buy_in)}` : 'Register · free'}
									</button>
								{/if}
								<a
									class="ui-btn small blue no-underline"
									href={resolve('/tournaments/[id]', { id: item.active_tournament_id })}
								>
									Open lobby
								</a>
							{:else}
								<span class="text-xs text-haze">Registration opens 30 min before start</span>
							{/if}
							{#if item.can_delete}
								<button
									type="button"
									class="ui-btn small"
									disabled={busy !== null}
									onclick={() =>
										run(`sched-del:${item.id}`, () => deleteScheduledTournament(item.id))}
								>
									Remove
								</button>
							{/if}
						</div>
					</li>
				{/each}
			</ul>
		{/if}
	</div>

	{#if error}<p class="error text-red-light" role="alert">{error}</p>{/if}
</section>
