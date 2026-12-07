<script lang="ts">
	// Selected Home-Game Club hub panel (P14.3):
	// - Copyable invite code & Leave club action
	// - Club cash tables & SNG/MTT tournaments launcher + 1-click join (no invite links needed)
	// - Season & all-time club leaderboards (strictly club hands' net, zero reloads)
	// - Member roster & owner/admin/member role management
	// Strictly D-1 play-money only and Q-4 zero club text chat.
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import type { ConfigResponse, TableSummary } from '../protocol-v2.ts';
	import {
		createTable,
		createTournament,
		fetchClubLeaderboard,
		leaveClub,
		registerTournament,
		removeClubMember,
		setClubMemberRole,
		startTournament,
		takeSeat,
		unregisterTournament
	} from './api.ts';
	import {
		canChangeRole,
		canRemoveMember,
		CLUB_MAX_MEMBERS,
		formatClubBb100,
		formatClubNet,
		roleBadgeClass,
		roleLabel,
		seasonStartedLabel,
		type ClubDetail,
		type ClubLeaderboardPeriod,
		type ClubLeaderboardResponse,
		type ClubRole
	} from './clubs.ts';
	import { affordableBuyIns, botsFor, BUY_INS, buyInLabel, seatsText } from './lobby.ts';
	import { chips } from './table.ts';
	import {
		buyInChoice,
		canStart,
		fieldChoice,
		lobbyAction,
		prizeLine,
		speedChoice,
		statusLine
	} from './tournament.ts';

	let {
		club,
		config,
		balance = null,
		highlightTableId = null,
		onupdated,
		onleft
	}: {
		club: ClubDetail;
		config: ConfigResponse | null;
		balance?: number | null;
		highlightTableId?: string | null;
		onupdated: (next: ClubDetail) => void;
		onleft: (clubId: string) => void;
	} = $props();

	let busy = $state<string | null>(null);
	let error = $state('');
	let notice = $state('');
	let copiedCode = $state(false);
	let confirmLeave = $state(false);

	// Leaderboard state
	let period = $state<ClubLeaderboardPeriod>('season');
	let board = $state<ClubLeaderboardResponse | null>(null);
	let boardLoading = $state(false);
	let boardError = $state('');
	let boardSeq = 0;

	async function loadBoard(clubId: string, chosenPeriod: ClubLeaderboardPeriod) {
		const seq = ++boardSeq;
		boardLoading = true;
		boardError = '';
		try {
			const res = await fetchClubLeaderboard(clubId, chosenPeriod);
			if (seq === boardSeq) board = res;
		} catch (e) {
			if (seq === boardSeq) boardError = e instanceof Error ? e.message : String(e);
		} finally {
			if (seq === boardSeq) boardLoading = false;
		}
	}

	$effect(() => {
		const cid = club.id;
		const p = period;
		confirmLeave = false;
		void loadBoard(cid, p);
	});

	// Cash table launcher form
	let cashOpen = $state(false);
	let cashSeats = $state(6);
	let cashBots = $state('heuristic');
	let cashBigBlind = $state(100);
	let cashBuyInBlinds = $state(100);
	const cashAffordable = $derived(affordableBuyIns(cashBigBlind, balance));
	const cashOfferedBots = $derived(botsFor(config?.bots ?? [], cashSeats));
	$effect(() => {
		if (cashAffordable.length && !cashAffordable.includes(cashBuyInBlinds)) {
			cashBuyInBlinds = cashAffordable.at(-1)!;
		}
	});
	$effect(() => {
		if (config && cashBots !== 'none' && !cashOfferedBots.some((b) => b.kind === cashBots)) {
			cashBots =
				cashOfferedBots.find((b) => b.kind === 'heuristic')?.kind ??
				cashOfferedBots[0]?.kind ??
				'none';
		}
	});

	// Tournament launcher form
	let tourneyOpen = $state(false);
	let tourneyKind = $state<'sng' | 'mtt'>('sng');
	let tourneySeats = $state(6);
	let tourneyField = $state(12);
	let tourneyBuyIn = $state(0);
	let tourneySpeed = $state(180);
	let tourneyBots = $state('heuristic');
	const MTT_SEATS = [6, 9];
	const MTT_BOTS = new Set([
		'heuristic',
		'medium',
		'hard',
		'lifelike',
		'random',
		'calling_station'
	]);
	$effect(() => {
		if (tourneyKind === 'mtt' && !MTT_SEATS.includes(tourneySeats)) tourneySeats = 9;
	});
	const tourneySeatChoices = $derived(
		tourneyKind === 'mtt' ? MTT_SEATS : (config?.seat_counts ?? [2, 3, 4, 5, 6, 7, 8, 9])
	);
	const tourneyBuyIns = $derived(config?.tournament_buy_ins ?? [0, 1000, 5000, 10000]);
	const tourneySpeeds = $derived(config?.tournament_level_seconds ?? [180, 300]);
	const tourneyFields = $derived(config?.tournament_fields ?? [12, 18, 27, 36]);
	const tourneyOfferedBots = $derived(
		botsFor(config?.bots ?? [], tourneySeats).filter(
			(b) => tourneyKind === 'sng' || MTT_BOTS.has(b.kind)
		)
	);
	$effect(() => {
		if (
			config &&
			tourneyBots !== 'none' &&
			!tourneyOfferedBots.some((b) => b.kind === tourneyBots)
		) {
			tourneyBots =
				tourneyOfferedBots.find((b) => b.kind === 'heuristic')?.kind ??
				tourneyOfferedBots[0]?.kind ??
				'none';
		}
	});

	async function copyInviteCode() {
		try {
			await navigator.clipboard.writeText(club.invite_code);
			copiedCode = true;
			setTimeout(() => (copiedCode = false), 2000);
		} catch {
			notice = `Invite code: ${club.invite_code}`;
		}
	}

	async function openCashTable(event: SubmitEvent) {
		event.preventDefault();
		busy = 'cash';
		error = '';
		notice = '';
		try {
			const made = await createTable({
				seats: cashSeats,
				bots: cashBots === 'none' ? null : cashBots,
				big_blind: cashBigBlind,
				buy_in: cashBuyInBlinds * cashBigBlind,
				private: true,
				club_id: club.id
			});
			cashOpen = false;
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			await goto(`${resolve('/')}?table=${encodeURIComponent(made.table_id)}`);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	async function openClubTournament(event: SubmitEvent) {
		event.preventDefault();
		busy = 'tourney';
		error = '';
		notice = '';
		try {
			const made = await createTournament({
				seats: tourneySeats,
				buy_in: tourneyBuyIn,
				level_seconds: tourneySpeed,
				bots: tourneyBots === 'none' ? null : tourneyBots,
				private: true,
				kind: tourneyKind,
				field: tourneyKind === 'mtt' ? tourneyField : null,
				club_id: club.id
			});
			tourneyOpen = false;
			if (tourneyKind === 'sng') {
				// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
				await goto(`${resolve('/')}?table=${encodeURIComponent(made.table_id)}`);
			} else {
				notice = 'Club multi-table tournament opened for registration.';
				onupdated(club);
			}
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	async function joinCashTable(table: TableSummary) {
		busy = `join:${table.table_id}`;
		error = '';
		try {
			if (!table.seated) {
				await takeSeat(table.table_id, {});
			}
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			await goto(`${resolve('/')}?table=${encodeURIComponent(table.table_id)}`);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	async function handleTournamentAction(
		t: TableSummary,
		action: 'register' | 'unregister' | 'start'
	) {
		busy = `t:${t.table_id}`;
		error = '';
		notice = '';
		try {
			if (action === 'register') {
				const reg = await registerTournament(t.table_id, null);
				if (!t.table_id.startsWith('mtt_')) {
					// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
					await goto(`${resolve('/')}?table=${encodeURIComponent(reg.table_id)}`);
					return;
				}
				notice = `Registered for ${t.name}.`;
			} else if (action === 'unregister') {
				await unregisterTournament(t.table_id);
				notice = `Unregistered from ${t.name}.`;
			} else {
				await startTournament(t.table_id);
				notice = `Started ${t.name}.`;
			}
			onupdated(club);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	async function changeRole(ref: string, role: ClubRole) {
		busy = `role:${ref}`;
		error = '';
		notice = '';
		try {
			const updated = await setClubMemberRole(club.id, ref, role);
			onupdated(updated);
			notice = `Updated role to ${roleLabel(role)}.`;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	async function kickMember(ref: string, name: string) {
		busy = `remove:${ref}`;
		error = '';
		notice = '';
		try {
			await removeClubMember(club.id, ref);
			notice = `Removed ${name} from ${club.name}.`;
			onupdated({
				...club,
				member_count: Math.max(0, club.member_count - 1),
				members: club.members.filter((m) => m.ref !== ref)
			});
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	async function handleLeave() {
		busy = 'leave';
		error = '';
		try {
			await leaveClub(club.id);
			onleft(club.id);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = null;
		}
	}

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';
	const heading = 'text-m text-gold text-shadow-ink';
	const joinedDate = (at: number) =>
		new Date(at * 1000).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
	const netTone = (net: number) =>
		net > 0 ? 'text-green-light' : net < 0 ? 'text-red-light' : 'text-paper-shade';
</script>

<div class="club-detail grid gap-8" data-club-id={club.id}>
	<section class="club-header {panel} grid gap-4" aria-label="Club overview">
		<div class="flex flex-wrap items-start justify-between gap-4">
			<div class="grid gap-1">
				<div class="flex flex-wrap items-center gap-2">
					<span class="tag bg-amber-deep px-2 text-s text-gold-light">[{club.tag}]</span>
					<h2 class="text-l text-gold text-shadow-ink">{club.name}</h2>
					<span class={['rounded-[4px] border px-2 py-0.5 text-xs', roleBadgeClass(club.role)]}>
						{roleLabel(club.role)}
					</span>
				</div>
				<p class="text-s text-paper-shade">
					{club.member_count} of {CLUB_MAX_MEMBERS} members · Season since
					{seasonStartedLabel(club.season_started_at)} · Play money only, no club chat.
				</p>
			</div>
			<div class="flex flex-wrap items-center gap-2">
				<span class="ui-inset inline-flex items-center gap-2 px-3 py-1.5 text-s text-paper">
					<span class="text-xs text-paper-shade">Invite code</span>
					<strong class="club-invite-code font-mono text-gold-light">{club.invite_code}</strong>
				</span>
				<button type="button" class="ui-btn small" onclick={copyInviteCode}>
					{copiedCode ? 'Copied' : 'Copy code'}
				</button>
				{#if !confirmLeave}
					<button
						type="button"
						class="ui-btn small"
						disabled={busy !== null}
						onclick={() => (confirmLeave = true)}
					>
						Leave club
					</button>
				{:else}
					<button
						type="button"
						class="ui-btn small red"
						disabled={busy !== null}
						onclick={handleLeave}
					>
						Confirm leave
					</button>
					<button
						type="button"
						class="ui-btn small"
						disabled={busy !== null}
						onclick={() => (confirmLeave = false)}
					>
						Cancel
					</button>
				{/if}
			</div>
		</div>
		{#if error}<p class="error text-s text-red-light" role="alert">{error}</p>{/if}
		{#if notice}<p class="notice text-s text-green-light" role="status">{notice}</p>{/if}
	</section>

	<section class="club-games {panel} grid gap-5" aria-label="Club tables and tournaments">
		<div class="flex flex-wrap items-center justify-between gap-3">
			<h3 class={heading}>Club games</h3>
			<div class="flex flex-wrap gap-2">
				<button
					type="button"
					class="ui-btn small amber open-club-cash"
					aria-expanded={cashOpen}
					aria-controls="club-cash-form"
					onclick={() => {
						cashOpen = !cashOpen;
						if (cashOpen) tourneyOpen = false;
					}}
				>
					Open club cash table
				</button>
				<button
					type="button"
					class="ui-btn small blue open-club-tourney"
					aria-expanded={tourneyOpen}
					aria-controls="club-tourney-form"
					onclick={() => {
						tourneyOpen = !tourneyOpen;
						if (tourneyOpen) cashOpen = false;
					}}
				>
					Open club tournament
				</button>
			</div>
		</div>
		<p class="text-s text-paper-shade">
			Club games are private to [{club.tag}] members — join directly here without pasting invite
			links.
		</p>

		{#if cashOpen}
			<form id="club-cash-form" class="ui-inset grid gap-4 px-5 py-4" onsubmit={openCashTable}>
				<h4 class="text-s text-gold-light">New club cash table</h4>
				<div class="grid grid-cols-2 gap-4 lt-460:grid-cols-1">
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Seats</span>
						<select class="ui-field w-full" name="club_cash_seats" bind:value={cashSeats}>
							{#each config?.seat_counts ?? [2, 3, 4, 5, 6, 7, 8, 9] as count (count)}
								<option value={count}>{count} seats</option>
							{/each}
						</select>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Fill empty seats</span>
						<select class="ui-field w-full" name="club_cash_bots" bind:value={cashBots}>
							<option value="none">No bots (humans only)</option>
							{#each cashOfferedBots as bot (bot.kind)}
								<option value={bot.kind}>{bot.label}</option>
							{/each}
						</select>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Blinds</span>
						<select class="ui-field w-full" name="club_cash_blinds" bind:value={cashBigBlind}>
							{#each config?.stakes ?? [{ small_blind: 50, big_blind: 100 }] as s (s.big_blind)}
								<option value={s.big_blind}>
									{chips(s.small_blind)}/{chips(s.big_blind)}
								</option>
							{/each}
						</select>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Buy-in</span>
						<select class="ui-field w-full" name="club_cash_buy_in" bind:value={cashBuyInBlinds}>
							{#each BUY_INS as b (b)}
								<option value={b} disabled={!cashAffordable.includes(b)}>
									{buyInLabel(b, cashBigBlind, chips)}
								</option>
							{/each}
						</select>
					</label>
				</div>
				<div class="flex flex-wrap gap-3">
					<button
						type="submit"
						class="ui-btn small amber"
						disabled={busy !== null || !cashAffordable.length}
					>
						{busy === 'cash' ? 'Opening…' : 'Launch club table'}
					</button>
					<button type="button" class="ui-btn small" onclick={() => (cashOpen = false)}>
						Cancel
					</button>
				</div>
			</form>
		{/if}

		{#if tourneyOpen}
			<form
				id="club-tourney-form"
				class="ui-inset grid gap-4 px-5 py-4"
				onsubmit={openClubTournament}
			>
				<h4 class="text-s text-gold-light">New club tournament</h4>
				<div class="grid grid-cols-2 gap-4 lt-460:grid-cols-1">
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Format</span>
						<select class="ui-field w-full" name="club_tourney_kind" bind:value={tourneyKind}>
							<option value="sng">Sit &amp; Go · one table</option>
							<option value="mtt">Multi-table tournament</option>
						</select>
					</label>
					{#if tourneyKind === 'mtt'}
						<label class="grid gap-1">
							<span class="text-xs text-paper-shade">Entrants</span>
							<select class="ui-field w-full" name="club_tourney_field" bind:value={tourneyField}>
								{#each tourneyFields as players (players)}
									<option value={players}>{fieldChoice(players, tourneySeats)}</option>
								{/each}
							</select>
						</label>
					{/if}
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Seats</span>
						<select class="ui-field w-full" name="club_tourney_seats" bind:value={tourneySeats}>
							{#each tourneySeatChoices as count (count)}
								<option value={count}>{count} seats</option>
							{/each}
						</select>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Play-chip buy-in</span>
						<select class="ui-field w-full" name="club_tourney_buy_in" bind:value={tourneyBuyIn}>
							{#each tourneyBuyIns as amt (amt)}
								<option value={amt} disabled={balance !== null && amt > balance}>
									{buyInChoice(amt)}
								</option>
							{/each}
						</select>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Blind speed</span>
						<select class="ui-field w-full" name="club_tourney_speed" bind:value={tourneySpeed}>
							{#each tourneySpeeds as secs (secs)}
								<option value={secs}>{speedChoice(secs)}</option>
							{/each}
						</select>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Fill empty seats</span>
						<select class="ui-field w-full" name="club_tourney_bots" bind:value={tourneyBots}>
							<option value="none">No bots (humans only)</option>
							{#each tourneyOfferedBots as bot (bot.kind)}
								<option value={bot.kind}>{bot.label}</option>
							{/each}
						</select>
					</label>
				</div>
				<div class="flex flex-wrap gap-3">
					<button
						type="submit"
						class="ui-btn small blue"
						disabled={busy !== null || (balance !== null && tourneyBuyIn > balance)}
					>
						{busy === 'tourney' ? 'Opening…' : 'Launch club tournament'}
					</button>
					<button type="button" class="ui-btn small" onclick={() => (tourneyOpen = false)}>
						Cancel
					</button>
				</div>
			</form>
		{/if}

		{#if club.tables.length === 0 && club.tournaments.length === 0}
			<p class="ui-inset px-5 py-4 text-s text-paper-shade">
				No active club games right now. Open a club cash table or tournament above to start playing.
			</p>
		{:else}
			{#if club.tables.length > 0}
				<div class="grid gap-2">
					<h4 class="text-s text-gold-light">Active cash tables ({club.tables.length})</h4>
					<ul class="grid gap-3">
						{#each club.tables as table (table.table_id)}
							<li
								class={[
									'club-table ui-inset flex flex-wrap items-center justify-between gap-3 px-4 py-3',
									highlightTableId === table.table_id && 'border border-gold-light'
								]}
								data-club-table={table.table_id}
							>
								<div class="grid min-w-0 gap-0.5">
									<strong class="truncate text-paper">{table.name}</strong>
									<span class="text-xs text-paper-shade">
										Blinds {chips(table.small_blind)}/{chips(table.big_blind)} · {seatsText(table)}
									</span>
								</div>
								<div class="flex flex-wrap gap-2">
									{#if table.seated}
										<a
											class="ui-btn small amber"
											href="{resolve('/')}?table={encodeURIComponent(table.table_id)}"
										>
											Return to seat
										</a>
									{:else if table.free_seats + table.bot_seats > 0 || table.hold}
										<button
											type="button"
											class="ui-btn small amber"
											disabled={busy !== null}
											onclick={() => joinCashTable(table)}
										>
											{busy === `join:${table.table_id}` ? 'Joining…' : 'Join table'}
										</button>
									{/if}
									<a
										class="ui-btn small"
										href="{resolve('/')}?table={encodeURIComponent(table.table_id)}"
									>
										Watch
									</a>
								</div>
							</li>
						{/each}
					</ul>
				</div>
			{/if}

			{#if club.tournaments.length > 0}
				<div class="grid gap-2">
					<h4 class="text-s text-gold-light">Active tournaments ({club.tournaments.length})</h4>
					<ul class="grid gap-3">
						{#each club.tournaments as t (t.table_id)}
							{@const info = t.tournament}
							{@const action = lobbyAction(t)}
							<li
								class={[
									'club-tournament ui-inset flex flex-wrap items-center justify-between gap-3 px-4 py-3',
									highlightTableId === t.table_id && 'border border-gold-light'
								]}
								data-club-tournament={t.table_id}
							>
								<div class="grid min-w-0 gap-0.5">
									<strong class="truncate text-paper">{t.name}</strong>
									{#if info}
										<span class="text-xs text-paper-shade">
											{statusLine(info)} · {prizeLine(info)}
										</span>
									{/if}
								</div>
								<div class="flex flex-wrap gap-2">
									{#if action === 'register'}
										<button
											type="button"
											class="ui-btn small amber"
											disabled={busy !== null ||
												(balance !== null && info != null && info.buy_in > balance)}
											onclick={() => handleTournamentAction(t, 'register')}
										>
											Register
										</button>
									{:else if (action === 'registered' || action === 'open') && info?.status === 'registering' && t.seated}
										<button
											type="button"
											class="ui-btn small"
											disabled={busy !== null}
											onclick={() => handleTournamentAction(t, 'unregister')}
										>
											Unregister
										</button>
									{/if}
									{#if info && canStart(info)}
										<button
											type="button"
											class="ui-btn small green"
											disabled={busy !== null}
											onclick={() => handleTournamentAction(t, 'start')}
										>
											Start now
										</button>
									{/if}
									{#if info?.your_table}
										<a
											class="ui-btn small amber"
											href="{resolve('/')}?table={encodeURIComponent(info.your_table)}"
										>
											Open table
										</a>
									{:else if !t.table_id.startsWith('mtt_')}
										<a
											class="ui-btn small"
											href="{resolve('/')}?table={encodeURIComponent(t.table_id)}"
										>
											Open
										</a>
									{/if}
								</div>
							</li>
						{/each}
					</ul>
				</div>
			{/if}
		{/if}
	</section>

	<section class="club-leaderboard {panel} grid gap-4" aria-label="Club leaderboard">
		<div class="flex flex-wrap items-center justify-between gap-3">
			<h3 class={heading}>Club standings</h3>
			<div class="flex gap-2" role="group" aria-label="Leaderboard period">
				<button
					type="button"
					class="ui-btn small choice"
					aria-pressed={period === 'season'}
					onclick={() => (period = 'season')}
				>
					Season
				</button>
				<button
					type="button"
					class="ui-btn small choice"
					aria-pressed={period === 'all'}
					onclick={() => (period = 'all')}
				>
					All time
				</button>
			</div>
		</div>
		<p class="text-s text-paper-shade">
			Tracks play-chip net from hands played at [{club.tag}] tables only — free reloads never count.
		</p>
		{#if boardError}
			<p class="text-s text-red-light" role="alert">{boardError}</p>
		{:else if boardLoading && !board}
			<p class="text-s text-paper-shade" role="status">Loading standings…</p>
		{:else if board && board.entries.length === 0}
			<p class="text-s text-paper-shade">No club standings recorded yet.</p>
		{:else if board}
			<div class="overflow-x-auto">
				<table class="w-full text-left text-s">
					<thead class="text-paper-shade">
						<tr>
							<th scope="col" class="py-2 pr-3 font-[400]">#</th>
							<th scope="col" class="py-2 pr-4 font-[400]">Player</th>
							<th scope="col" class="py-2 pr-3 text-right font-[400]">Hands</th>
							<th scope="col" class="py-2 pr-3 text-right font-[400]">Cash net</th>
							<th scope="col" class="py-2 pr-3 text-right font-[400]">BB/100</th>
							<th scope="col" class="py-2 pr-3 text-right font-[400]">Wins</th>
							<th scope="col" class="py-2 text-right font-[400]">Pts</th>
						</tr>
					</thead>
					<tbody class="text-paper">
						{#each board.entries as entry (entry.ref)}
							<tr class={['border-t-2 border-deep-slate', entry.you && 'bg-deep-slate']}>
								<td class="py-2 pr-3 text-paper-shade">{entry.rank}</td>
								<th scope="row" class="py-2 pr-4 font-[400]">
									<a
										class={[
											'no-underline hover:text-gold-light',
											entry.you ? 'text-gold-light' : 'text-paper'
										]}
										href="{resolve('/player')}?name={encodeURIComponent(entry.name)}"
									>
										{entry.name}
									</a>
									{#if entry.you}
										<span class="ml-1 text-xs text-paper-shade">(you)</span>
									{/if}
								</th>
								<td class="py-2 pr-3 text-right">{entry.hands}</td>
								<td class={['py-2 pr-3 text-right', netTone(entry.cash_net)]}>
									{formatClubNet(entry.cash_net)}
								</td>
								<td class="py-2 pr-3 text-right text-paper-shade">
									{formatClubBb100(entry.bb_per_100)}
								</td>
								<td class="py-2 pr-3 text-right">{entry.tournament_wins}</td>
								<td class="py-2 text-right text-gold-light">{entry.tournament_points}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	</section>

	<section class="club-roster {panel} grid gap-4" aria-label="Club members">
		<h3 class={heading}>Members ({club.members.length})</h3>
		<ul class="grid gap-3">
			{#each club.members as member (member.ref)}
				<li
					class="club-member ui-inset flex flex-wrap items-center justify-between gap-3 px-4 py-3"
					data-member-ref={member.ref}
					data-member-role={member.role}
				>
					<div class="flex min-w-0 flex-wrap items-center gap-2">
						<a
							class={[
								'truncate no-underline hover:text-gold-light',
								member.you ? 'text-gold-light' : 'text-paper'
							]}
							href="{resolve('/player')}?name={encodeURIComponent(member.name)}"
						>
							{member.name}
						</a>
						<span class={['rounded-[4px] border px-2 py-0.5 text-xs', roleBadgeClass(member.role)]}>
							{roleLabel(member.role)}
						</span>
						<span class="text-xs text-haze">Joined {joinedDate(member.joined_at)}</span>
					</div>
					<div class="flex flex-wrap gap-2">
						{#if canChangeRole(club.role, member)}
							{#if member.role === 'member'}
								<button
									type="button"
									class="ui-btn small blue"
									disabled={busy !== null}
									onclick={() => changeRole(member.ref, 'admin')}
								>
									Make admin
								</button>
							{:else if member.role === 'admin'}
								<button
									type="button"
									class="ui-btn small"
									disabled={busy !== null}
									onclick={() => changeRole(member.ref, 'member')}
								>
									Remove admin
								</button>
							{/if}
						{/if}
						{#if canRemoveMember(club.role, member)}
							<button
								type="button"
								class="ui-btn small red"
								disabled={busy !== null}
								onclick={() => kickMember(member.ref, member.name)}
							>
								Remove
							</button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	</section>
</div>
