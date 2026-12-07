<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { goto, replaceState } from '$app/navigation';
	import { resolve } from '$app/paths';
	import ConnectionStatus from '#lib/components/ConnectionStatus.svelte';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { MAX_OPEN_TABLES, NlConnection } from '#lib/nl/connection.svelte.ts';
	import { isAllDrillId } from '#lib/nl/coach-studio.ts';
	import NlLobby from '#lib/nl/NlLobby.svelte';
	import NlTable from '#lib/nl/NlTable.svelte';
	import { fullTitle, publicPage } from '#lib/nl/pages.ts';
	import { TabAlert } from '#lib/nl/tab-alert.ts';
	import { myTurn as myTurnAt } from '#lib/nl/table.ts';
	import TableSwitcher, { type TileLayout } from '#lib/nl/TableSwitcher.svelte';

	// The no-limit table on protocol v2, served by the Node server's /ws.
	// Supports multi-tabling up to 4 open tables per tab, optional 2-up / 2×2
	// desktop tile layouts, and `/?table=<id>` deep-link routing (P13.4).
	const connection = new NlConnection();
	let ready = $state(false);
	/** A private table's invite code, from a link such as `/?invite=…` (P4.3). */
	let invite = $state<string | null>(null);
	/** Optional desktop tile mode (`single`, `split` 2-up, `grid` 2×2). */
	let tileLayout = $state<TileLayout>('single');

	function inviteUsed() {
		invite = null;
		replaceState(resolve('/'), {});
	}

	let toast = $state<string | null>(null);
	let toastTimer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		const notice = connection.notice;
		if (!notice) return;
		toast = notice.text;
		clearTimeout(toastTimer);
		toastTimer = setTimeout(() => (toast = null), 3500);
	});

	// In the lobby, keep the wallet current: leaving mid-hand cashes out
	// only when that hand ends, a moment after the page is back here.
	const showingLobby = $derived(connection.openTables.length === 0 || connection.browsingLobby);
	$effect(() => {
		if (!ready || !showingLobby) return;
		void connection.refreshBalance();
		const timer = setInterval(() => void connection.refreshBalance(), 3000);
		return () => clearInterval(timer);
	});

	// Clear a stale `/?table=` query param once the user returns to the lobby with no open tables.
	$effect(() => {
		if (!ready || connection.openTables.length > 0 || invite !== null) return;
		if (typeof location !== 'undefined' && new URLSearchParams(location.search).has('table')) {
			replaceState(resolve('/'), {});
		}
	});

	// Effective tile layout clamped to the current number of open tables.
	const effectiveLayout = $derived.by((): TileLayout => {
		const n = connection.openTables.length;
		if (n < 2) return 'single';
		if (n === 2 && tileLayout === 'grid') return 'split';
		return tileLayout;
	});

	// Which open table IDs are rendered in the current layout.
	const tiledTableIds = $derived.by((): string[] => {
		const open = connection.openTables;
		if (effectiveLayout === 'grid') return open.slice(0, MAX_OPEN_TABLES);
		if (effectiveLayout === 'split') {
			const active = connection.tableId;
			if (!active || !open.includes(active)) return open.slice(0, 2);
			const other = open.find((id) => id !== active);
			return other ? [active, other] : [active];
		}
		return connection.tableId ? [connection.tableId] : [];
	});

	const showSwitcher = $derived(
		connection.openTables.length >= 2 ||
			(connection.openTables.length >= 1 && connection.browsingLobby)
	);
	const atTable = $derived(
		!showingLobby && connection.tableId !== null && connection.view !== null
	);

	// A table opens at its top, wherever the lobby was scrolled to: on a phone the
	// table, its seats and the action panel are exactly the first screen.
	$effect(() => {
		if (atTable) window.scrollTo(0, 0);
	});

	// Shared clock for switcher turn-urgency countdowns.
	let localNow = $state(Date.now() / 1000);
	$effect(() => {
		if (connection.openTables.length === 0) return;
		const timer = setInterval(() => (localNow = Date.now() / 1000), 250);
		return () => clearInterval(timer);
	});
	const now = $derived(localNow - connection.clockOffset);

	// Unified browser tab title & favicon alert across all open tables (P13.2, P13.4).
	const anyMyTurn = $derived(
		connection.openTables.some((tid) => {
			const v = connection.views[tid];
			return v ? myTurnAt(v) : false;
		})
	);
	const tabAlert = new TabAlert();
	$effect(() => {
		tabAlert.update(anyMyTurn);
	});
	onDestroy(() => tabAlert.restore());

	const joining = 'joining mt-[12vh] animate-wait text-center text-mist text-shadow-ink';

	onMount(() => {
		const params = new URLSearchParams(location.search);
		invite = params.get('invite');
		const deepTable = params.get('table');
		const deepTournament = params.get('tournament');
		const deepDrill = params.get('drill');
		const deepSeatsRaw = Number(params.get('seats'));
		const deepStackRaw = Number(params.get('stack_bb'));
		if (deepTournament && !deepTable && !invite) {
			void goto(resolve('/tournaments/[id]', { id: deepTournament }));
			return;
		}
		const onVisibility = () => tabAlert.update(anyMyTurn);
		document.addEventListener('visibilitychange', onVisibility);
		void connection
			.start(deepTable)
			.then(async () => {
				if (deepDrill && isAllDrillId(deepDrill) && !deepTable && !invite) {
					await connection.practiceSetup({
						kind: 'drill',
						drill: deepDrill,
						...(Number.isInteger(deepSeatsRaw) && deepSeatsRaw >= 2 && deepSeatsRaw <= 9
							? { seats: deepSeatsRaw }
							: {}),
						...(Number.isInteger(deepStackRaw) && deepStackRaw >= 10 && deepStackRaw <= 200
							? { stack_bb: deepStackRaw }
							: {})
					});
					replaceState(resolve('/'), {});
				}
			})
			.catch((e: unknown) => {
				connection.notify(`Could not start drill: ${e instanceof Error ? e.message : String(e)}`);
			})
			.finally(() => (ready = true));
		return () => {
			document.removeEventListener('visibilitychange', onVisibility);
			tabAlert.restore();
			clearTimeout(toastTimer);
			connection.disconnect();
		};
	});
</script>

<svelte:head>
	<title>{fullTitle(publicPage('/'))}</title>
</svelte:head>

<SiteHeader atTable={!showingLobby && connection.tableId !== null}>
	{#if connection.player}
		<span
			class="me overflow-hidden text-ellipsis whitespace-nowrap text-paper-shade text-shadow-ink lt-640:max-w-[46vw] lt-640:text-s"
		>
			{connection.player.name}
		</span>
	{/if}
	<ConnectionStatus status={connection.status} />
</SiteHeader>

<main
	class={[
		'mx-auto p-8',
		!showingLobby && connection.tableId !== null
			? 'at-table max-w-[1440px] lt-640:px-2 lt-640:pt-[max(4px,env(safe-area-inset-top))] lt-640:pb-0 side:pt-0 side:pb-0 side:pr-[max(8px,env(safe-area-inset-right))] side:pl-[max(8px,env(safe-area-inset-left))]'
			: 'max-w-[1080px] lt-640:px-4 lt-640:pt-4 lt-640:pb-6'
	]}
>
	{#if !ready}
		<p class={joining} role="status">Shuffling up…</p>
	{:else}
		{#if showSwitcher}
			<TableSwitcher
				{connection}
				layout={effectiveLayout}
				{now}
				onlayout={(mode) => (tileLayout = mode)}
			/>
		{/if}
		{#if showingLobby}
			<NlLobby
				{connection}
				message={connection.closedMessage ?? ''}
				{invite}
				oninvited={inviteUsed}
			/>
		{:else if effectiveLayout === 'single'}
			{#if connection.tableId && connection.view}
				<NlTable
					view={connection.view}
					connection={connection.slot(connection.tableId)}
					voiceEnabled={true}
					manageTabAlert={false}
					hasSwitcher={showSwitcher}
					onaddtable={connection.openTables.length < MAX_OPEN_TABLES
						? () => connection.openLobbyToAdd()
						: undefined}
				/>
			{:else}
				<p class={joining} role="status">Joining your table…</p>
			{/if}
		{:else}
			<div
				class="tile-grid grid grid-cols-2 gap-4 tall:grid-cols-1"
				data-tile-layout={effectiveLayout}
			>
				{#each tiledTableIds as tid (tid)}
					{@const v = connection.views[tid]}
					{@const isFocused = connection.tableId === tid}
					{#if v}
						<NlTable
							view={v}
							connection={connection.slot(tid)}
							compact={true}
							focused={isFocused}
							voiceEnabled={isFocused}
							manageTabAlert={false}
							onfocus={() => connection.focusTable(tid)}
						/>
					{:else}
						<div class="ui-inset grid min-h-[320px] place-items-center p-6">
							<p class="animate-wait text-mist" role="status">Joining your table…</p>
						</div>
					{/if}
				{/each}
			</div>
		{/if}
	{/if}
</main>

{#if toast}
	<div
		class="toast ui-danger fixed bottom-[calc(20px+env(safe-area-inset-bottom))] left-1/2 z-20 max-w-[calc(100vw-32px)] -translate-x-1/2 animate-drop px-6 py-3 text-shadow-ink"
		role="alert"
	>
		{toast}
	</div>
{/if}
