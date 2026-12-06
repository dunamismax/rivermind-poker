<script lang="ts">
	// Sit & Go tournaments in the lobby (P11.6): the ones registering or under way, the
	// player's own, and a form for one of their own. Play money only (D-1): a buy-in and
	// a prize are play chips.
	import type { ConfigResponse, TableSummary } from '../protocol-v2.ts';
	import {
		fetchTournamentHistory,
		listTournaments,
		startTournament,
		unregisterTournament
	} from './api.ts';
	import type { NlConnection } from './connection.svelte.ts';
	import { botsFor, inviteLink as inviteLinkFor } from './lobby.ts';
	import {
		buyInChoice,
		canStart,
		fieldChoice,
		lobbyAction,
		prizeLine,
		speedChoice,
		statusLine,
		TOURNAMENT_FILL_NOTE,
		TOURNAMENT_NOTE,
		trophiesLine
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
	let busy = $state<string | null>(null);
	let error = $state('');
	let open = $state(false);
	let seats = $state(6);
	let buyIn = $state(0);
	let levelSeconds = $state(180);
	let bots = $state('heuristic');
	let privateGame = $state(false);
	/** A Sit & Go at one table, or a multi-table tournament (MTT). */
	let kind = $state<'sng' | 'mtt'>('sng');
	let field = $state(12);
	const MTT_SEATS = [6, 9];
	/** Lifelike's personas belong to one table, so it fills Sit & Gos alone. */
	const MTT_BOTS = new Set(['heuristic', 'medium', 'hard', 'random', 'calling_station']);
	$effect(() => {
		if (kind === 'mtt' && !MTT_SEATS.includes(seats)) seats = 9;
	});

	const buyIns = $derived(config?.tournament_buy_ins ?? [0, 1000, 5000, 10000]);
	const speeds = $derived(config?.tournament_level_seconds ?? [180, 300]);
	const seatChoices = $derived(
		kind === 'mtt' ? MTT_SEATS : (config?.seat_counts ?? [2, 3, 4, 5, 6, 7, 8, 9])
	);
	const fields = $derived(config?.tournament_fields ?? [12, 18, 27, 36]);
	const offered = $derived(
		botsFor(config?.bots ?? [], seats).filter((b) => kind === 'sng' || MTT_BOTS.has(b.kind))
	);
	$effect(() => {
		if (config && bots !== 'none' && !offered.some((b) => b.kind === bots)) {
			bots = offered.find((b) => b.kind === 'heuristic')?.kind ?? offered[0]?.kind ?? 'none';
		}
	});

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
			list = await listTournaments();
			// An MTT the player registered for has started: take them to their table.
			const started = list.find(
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
		const timer = setInterval(() => void refresh(), REFRESH_MS);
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
				field: kind === 'mtt' ? field : null
			});
			open = false;
		});
	}

	const fieldLabel = 'field-label mb-3 block text-gold text-shadow-ink';
</script>

<section
	class="tournaments ui-panel grid min-w-0 gap-5 px-7 pt-6 pb-7"
	aria-labelledby="tournaments-title"
>
	<!-- Wraps in wider system fonts (DejaVu Sans on Linux) where "Tournaments" + "New tournament" exceeds 375px. -->
	<div class="head flex flex-wrap items-center justify-between gap-x-6 gap-y-4">
		<h2 id="tournaments-title" class="text-l text-gold text-shadow-ink">Tournaments</h2>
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
			{#if kind === 'mtt'}
				<label>
					<span class={fieldLabel}>Players</span>
					<select class="ui-field w-full" name="field" bind:value={field}>
						{#each fields as players (players)}
							<option value={players}>{fieldChoice(players, seats)}</option>
						{/each}
					</select>
				</label>
			{/if}
			<label>
				<span class={fieldLabel}>{kind === 'mtt' ? 'Seats a table' : 'Seats'}</span>
				<select class="ui-field w-full" name="seats" bind:value={seats}>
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
	{#if error}<p class="error text-red-light" role="alert">{error}</p>{/if}
</section>
