<script lang="ts">
	// Home-Game Clubs hub (P14.3): create/join invite-only play-money clubs,
	// manage member roles, launch & join club-scoped cash tables and SNG/MTT
	// tournaments, and view season/all-time club standings.
	// Strictly D-1 play-money only, Q-4 zero club chat, Q-6 zero third-party tracking.
	import { onMount } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import {
		ApiError,
		createClub,
		fetchClub,
		fetchClubs,
		fetchConfig,
		fetchWallet,
		joinClub,
		startSession
	} from '#lib/nl/api.ts';
	import ClubDetailPanel from '#lib/nl/ClubDetailPanel.svelte';
	import {
		CLUB_NAME_MAX,
		CLUB_TAG_MAX,
		CLUBS_NOTE,
		CLUBS_TITLE,
		clubNameProblem,
		clubTagProblem,
		normalizeClubInviteCode,
		roleBadgeClass,
		roleLabel,
		type ClubDetail,
		type ClubListResponse
	} from '#lib/nl/clubs.ts';
	import type { ConfigResponse } from '#lib/protocol-v2.ts';

	let list = $state<ClubListResponse | null>(null);
	let selected = $state<ClubDetail | null>(null);
	let config = $state<ConfigResponse | null>(null);
	let balance = $state<number | null>(null);
	let highlightTableId = $state<string | null>(null);

	let loading = $state(true);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);

	// Create form
	let newName = $state('');
	let newTag = $state('');
	// Join form
	let inviteCode = $state('');

	const panel = 'ui-panel px-8 pt-6 pb-8 lt-600:px-4';
	const heading = 'mb-3 text-m text-gold text-shadow-ink';

	async function loadList(preferClubId: string | null = null) {
		loading = true;
		error = null;
		try {
			let data: ClubListResponse;
			try {
				data = await fetchClubs();
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				data = await fetchClubs();
			}
			list = data;
			const targetId =
				preferClubId && data.clubs.some((c) => c.id === preferClubId)
					? preferClubId
					: selected && data.clubs.some((c) => c.id === selected?.id)
						? selected.id
						: (data.clubs[0]?.id ?? null);
			if (targetId) {
				selected = await fetchClub(targetId);
			} else {
				selected = null;
			}
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			loading = false;
		}
	}

	async function selectClub(clubId: string) {
		busy = true;
		error = null;
		try {
			selected = await fetchClub(clubId);
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			replaceState(`${resolve('/clubs')}?club=${encodeURIComponent(clubId)}`, {});
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	async function handleCreate(event: SubmitEvent) {
		event.preventDefault();
		error = null;
		notice = null;
		const nameErr = clubNameProblem(newName);
		if (nameErr) {
			error = nameErr;
			return;
		}
		const tagErr = clubTagProblem(newTag);
		if (tagErr) {
			error = tagErr;
			return;
		}
		busy = true;
		try {
			const created = await createClub(newName.trim(), newTag.trim());
			newName = '';
			newTag = '';
			selected = created;
			notice = `Created [${created.tag}] ${created.name}. Share code ${created.invite_code} with friends.`;
			list = await fetchClubs();
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			replaceState(`${resolve('/clubs')}?club=${encodeURIComponent(created.id)}`, {});
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	async function handleJoin(event: SubmitEvent) {
		event.preventDefault();
		error = null;
		notice = null;
		const code = normalizeClubInviteCode(inviteCode);
		if (!code) {
			error = 'Enter a club invite code.';
			return;
		}
		busy = true;
		try {
			const joined = await joinClub(code);
			inviteCode = '';
			selected = joined;
			notice = `Joined [${joined.tag}] ${joined.name}.`;
			list = await fetchClubs();
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- the path is resolved; only the query is added
			replaceState(`${resolve('/clubs')}?club=${encodeURIComponent(joined.id)}`, {});
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	async function handleClubUpdated(updated: ClubDetail) {
		selected = updated;
		try {
			const [freshList, freshDetail] = await Promise.all([fetchClubs(), fetchClub(updated.id)]);
			list = freshList;
			selected = freshDetail;
		} catch {
			// Optimistic update already applied.
		}
	}

	async function handleClubLeft(leftId: string) {
		notice = 'Left club.';
		if (selected?.id === leftId) selected = null;
		replaceState(resolve('/clubs'), {});
		await loadList(null);
	}

	onMount(() => {
		const params = new URLSearchParams(location.search);
		const wantedClub = params.get('club');
		highlightTableId = params.get('table');
		void loadList(wantedClub);
		fetchConfig()
			.then((c) => (config = c))
			.catch(() => {});
		fetchWallet()
			.then((w) => (balance = w.balance))
			.catch(() => {});
	});
</script>

<svelte:head>
	<title>{CLUBS_TITLE} · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/friends')}>Friends</a>
	<a class="ui-btn small lt-460:hidden" href={resolve('/profile')}>Your profile</a>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto grid max-w-[900px] gap-8 p-8 text-mist lt-600:p-4">
	<section class="intro {panel} grid gap-4">
		<div class="flex flex-wrap items-baseline justify-between gap-2">
			<h2 class="text-l text-gold text-shadow-ink">{CLUBS_TITLE}</h2>
			<span class="tag bg-ink px-2 text-xs text-paper-shade">Play money only · No club chat</span>
		</div>
		<p>{CLUBS_NOTE}</p>
		{#if list?.unable}
			<p class="unable text-paper">
				{list.unable}
				<a class="text-gold-light" href={resolve('/profile')}>Your profile</a>
			</p>
		{:else if list}
			<div class="mt-2 grid grid-cols-2 gap-6 lt-600:grid-cols-1">
				<form class="ui-inset grid content-start gap-3 px-5 py-4" onsubmit={handleCreate}>
					<h3 class="text-s text-gold-light">Create a club</h3>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Club name</span>
						<input
							class="ui-field w-full"
							name="club_name"
							placeholder="Friday Night Felt"
							maxlength={CLUB_NAME_MAX}
							required
							bind:value={newName}
						/>
					</label>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Tag (2–5 letters/digits)</span>
						<input
							class="ui-field w-full uppercase"
							name="club_tag"
							placeholder="FNF"
							maxlength={CLUB_TAG_MAX}
							required
							bind:value={newTag}
						/>
					</label>
					<button type="submit" class="ui-btn small amber" disabled={busy}>Create club</button>
				</form>

				<form class="ui-inset grid content-start gap-3 px-5 py-4" onsubmit={handleJoin}>
					<h3 class="text-s text-gold-light">Join by invite code</h3>
					<label class="grid gap-1">
						<span class="text-xs text-paper-shade">Club invite code</span>
						<input
							class="ui-field w-full font-mono uppercase"
							name="club_invite_code"
							placeholder="ABCD2345EF"
							autocomplete="off"
							spellcheck="false"
							maxlength="24"
							required
							bind:value={inviteCode}
						/>
					</label>
					<p class="text-xs text-haze">
						Ask a club member for their invite code to join their private hub.
					</p>
					<button type="submit" class="ui-btn small blue" disabled={busy}>Join club</button>
				</form>
			</div>
		{/if}
		{#if loading && !list}
			<p class="text-s text-paper-shade" role="status">Loading clubs…</p>
		{/if}
		{#if error}<p class="error text-s text-red-light" role="alert">{error}</p>{/if}
		{#if notice}<p class="notice text-s text-green-light" role="status">{notice}</p>{/if}
	</section>

	{#if list && !list.unable}
		<section class="my-clubs {panel}" aria-label="Your clubs">
			<h3 class={heading}>Your clubs ({list.clubs.length})</h3>
			{#if list.clubs.length === 0}
				<p class="text-s text-paper-shade">
					You are not in any clubs yet. Create one above or join with an invite code.
				</p>
			{:else}
				<div class="flex flex-wrap gap-3" role="group" aria-label="Select a club">
					{#each list.clubs as item (item.id)}
						{@const active = selected?.id === item.id}
						<button
							type="button"
							aria-pressed={active}
							class="club-tab ui-btn small choice flex items-center gap-2"
							data-club-tab={item.id}
							disabled={busy}
							onclick={() => selectClub(item.id)}
						>
							<span class="font-mono text-xs">[{item.tag}]</span>
							<span>{item.name}</span>
							<span
								class={['rounded-[4px] border px-1.5 py-0.5 text-xs', roleBadgeClass(item.role)]}
							>
								{roleLabel(item.role)}
							</span>
							<span class={['text-xs', active ? 'text-amber-deep' : 'text-paper-shade']}>
								{item.member_count}m{#if item.active_games > 0}
									· {item.active_games} live{/if}
							</span>
						</button>
					{/each}
				</div>
			{/if}
		</section>

		{#if selected}
			<ClubDetailPanel
				club={selected}
				{config}
				{balance}
				{highlightTableId}
				onupdated={handleClubUpdated}
				onleft={handleClubLeft}
			/>
		{/if}
	{/if}
</main>
