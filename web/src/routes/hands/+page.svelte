<script lang="ts">
	// Your hands (P4.6, P6.1, P15.1): the Hand History Studio — every finished hand
	// this player was dealt into, newest first, with indexed filtering, private study
	// bookmarks (tags + notes), personal PokerStars/PHH/JSON exports, and the upgraded
	// Hand Replay. Folded and mucked hands never reach the page (D-2).
	// `/hands?hand=ID` opens one of the player's hands directly.
	import { onMount } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { resolve } from '$app/paths';
	import TableCard from '#lib/nl/TableCard.svelte';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import {
		ApiError,
		deleteHandBookmark,
		fetchAccount,
		fetchConfig,
		fetchHand,
		fetchHandExport,
		fetchHands,
		fetchHandsBatchExport,
		fetchStats,
		importPracticeHand,
		saveHandBookmark,
		startSession
	} from '#lib/nl/api.ts';
	import CoachCard from '#lib/nl/CoachCard.svelte';
	import {
		EPHEMERAL_IMPORT_PRIVACY,
		EPHEMERAL_IMPORT_TITLE,
		importedSpotToCoachAdvice,
		importedToHandDetail,
		type EphemeralImportedHand
	} from '#lib/nl/coach-studio.ts';
	import HandReplay from '#lib/nl/HandReplay.svelte';
	import {
		activeFilterCount,
		BOOKMARK_MAX_NOTE_LENGTH,
		BOOKMARK_MAX_TAG_LENGTH,
		BOOKMARK_MAX_TAGS,
		BOOKMARK_PRESET_TAGS,
		emptyHandFilters,
		EXPORT_FORMAT_LABELS,
		EXPORT_FORMATS,
		EXPORT_SHORT_LABELS,
		filterDateError,
		HAND_POSITIONS,
		toggleBookmarkTag,
		type HandExportFormat,
		type HandStudioDetail,
		type HandStudioFilters,
		type HandStudioSummary
	} from '#lib/nl/hand-studio.ts';
	import { NO_STATS, STATS_NOTE, STATS_TITLE, practiceLine, statLines } from '#lib/nl/stats.ts';
	import { playerNotes } from '#lib/nl/notes.svelte.ts';
	import type { StatsResponse } from '#lib/protocol-v2.ts';

	const DEFAULT_STAKES = ['25/50', '50/100', '100/200', '500/1000'];
	const SEAT_COUNTS = [2, 3, 4, 5, 6, 7, 8, 9] as const;

	let hands = $state<HandStudioSummary[]>([]);
	let more = $state(false);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let open = $state<HandStudioDetail | null>(null);
	let opening = $state<string | null>(null);
	/** The competitive stats (P6.2), once loaded. */
	let stats = $state<StatsResponse | null>(null);
	let lifelikeAvailable = $state(false);
	let stakesOptions = $state<string[]>(DEFAULT_STAKES);
	const lines = $derived(stats ? statLines(stats) : []);
	const practice = $derived(stats ? practiceLine(stats) : null);

	// Studio filters (P15.1)
	let filters = $state<HandStudioFilters>(emptyHandFilters());
	let moreFilters = $state(false);
	let filterError = $state<string | null>(null);
	const activeCount = $derived(activeFilterCount(filters));
	const advancedCount = $derived(
		(filters.stakes ? 1 : 0) +
			(filters.seats ? 1 : 0) +
			(filters.position ? 1 : 0) +
			(filters.showdown ? 1 : 0) +
			(filters.tag.trim() ? 1 : 0) +
			(filters.fromDate ? 1 : 0) +
			(filters.toDate ? 1 : 0)
	);

	// Personal exports (P15.1): strictly personal copy/download, never public shared URLs (D-37).
	let batchFormat = $state<HandExportFormat>('pokerstars');
	let batchExporting = $state(false);
	let batchNotice = $state<string | null>(null);
	let singleFormat = $state<HandExportFormat>('pokerstars');
	let singleExporting = $state(false);
	let singleNotice = $state<string | null>(null);

	// Private study bookmark editor for the currently open hand (P15.1).
	let draftTags = $state<string[]>([]);
	let draftNote = $state('');
	let customTag = $state('');
	let bookmarkSaving = $state(false);
	let bookmarkNotice = $state<string | null>(null);
	let bookmarkError = $state<string | null>(null);
	const presetLower = new Set(BOOKMARK_PRESET_TAGS.map((t) => t.toLowerCase()));
	const customDraftTags = $derived(draftTags.filter((t) => !presetLower.has(t.toLowerCase())));
	const noteChars = $derived([...draftNote].length);

	// Ephemeral external hand import (P15.3, Q-18): strictly in-memory, never saved to stats or training data.
	let importOpen = $state(false);
	let importText = $state('');
	let importBusy = $state(false);
	let importError = $state<string | null>(null);
	let importedHand = $state<EphemeralImportedHand | null>(null);
	let importedSpotIdx = $state<number>(0);
	const importedDetail = $derived(importedHand ? importedToHandDetail(importedHand.parsed) : null);
	const importedAdvice = $derived(
		importedHand ? importedSpotToCoachAdvice(importedHand, importedSpotIdx) : null
	);

	async function runImport(solveSpot: number | null = null) {
		const raw = importText.trim();
		if (!raw || importBusy) return;
		importBusy = true;
		importError = null;
		try {
			let res: EphemeralImportedHand;
			try {
				res = await importPracticeHand(raw, solveSpot);
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				res = await importPracticeHand(raw, solveSpot);
			}
			// If first parse found a solvable postflop spot and caller didn't pick one yet, solve it immediately.
			if (solveSpot === null && res.solved_spot === null) {
				const firstSolvable = res.spots.findIndex((s) => s.solvable_heads_up);
				if (firstSolvable >= 0) {
					try {
						res = await importPracticeHand(raw, firstSolvable);
						importedSpotIdx = firstSolvable;
					} catch {
						importedSpotIdx = firstSolvable;
					}
				} else {
					importedSpotIdx = 0;
				}
			} else if (solveSpot !== null) {
				importedSpotIdx = solveSpot;
			}
			importedHand = res;
		} catch (e) {
			importError = e instanceof Error ? e.message : String(e);
		} finally {
			importBusy = false;
		}
	}

	function clearImport() {
		importText = '';
		importedHand = null;
		importError = null;
		importedSpotIdx = 0;
	}

	const when = (at: number) =>
		new Date(at * 1000).toLocaleString('en-US', {
			month: 'short',
			day: 'numeric',
			hour: 'numeric',
			minute: '2-digit'
		});
	const signed = (n: number) =>
		n > 0 ? `+${n.toLocaleString('en-US')}` : n.toLocaleString('en-US');

	const panel = 'px-8 pt-6 pb-8 lt-600:px-4 lt-600:pt-5 lt-600:pb-6';
	/** A result's colour: won, lost or even. */
	const tone = (net: number) =>
		net > 0 ? 'won text-green-light' : net < 0 ? 'lost text-red-light' : 'text-paper-shade';

	function syncBookmarkDraft(detail: HandStudioDetail | null) {
		draftTags = detail?.bookmark ? [...detail.bookmark.tags] : [];
		draftNote = detail?.bookmark?.note ?? '';
		customTag = '';
		bookmarkNotice = null;
		bookmarkError = null;
		singleNotice = null;
	}

	function triggerDownload(text: string, filename: string, contentType: string) {
		const blob = new Blob([text], { type: contentType });
		const url = URL.createObjectURL(blob);
		const link = document.createElement('a');
		link.href = url;
		link.download = filename;
		document.body.appendChild(link);
		link.click();
		link.remove();
		setTimeout(() => URL.revokeObjectURL(url), 1000);
	}

	async function load(before: string | null = null, withMeta = false) {
		const dateProblem = filterDateError(filters);
		if (dateProblem) {
			filterError = dateProblem;
			return;
		}
		filterError = null;
		loading = true;
		error = null;
		const snapshot: HandStudioFilters = { ...filters };
		try {
			let page;
			try {
				page = await fetchHands(before, fetch, snapshot);
			} catch (e) {
				if (!(e instanceof ApiError) || e.status !== 401) throw e;
				await startSession();
				page = await fetchHands(before, fetch, snapshot);
			}
			hands = before ? [...hands, ...page.hands] : page.hands;
			more = page.more;
			if (withMeta && !before) {
				// The figures come after the list, which is what the page is for.
				fetchStats()
					.then((s) => (stats = s))
					.catch(() => {
						// The page works without them.
					});
				fetchConfig()
					.then((c) => {
						lifelikeAvailable = c.bots.some(
							(b) => b.kind === 'lifelike' && (!b.seats || b.seats.includes(2))
						);
						if (c.stakes.length) {
							stakesOptions = c.stakes.map((s) => `${s.small_blind}/${s.big_blind}`);
						}
					})
					.catch(() => {
						// Defaults still work cleanly without config.
					});
				fetchAccount()
					.then((a) => playerNotes.sync(a.signed_in))
					.catch(() => playerNotes.sync(false));
			}
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			loading = false;
		}
	}

	function applyFilters(event?: Event) {
		event?.preventDefault();
		batchNotice = null;
		void load(null);
	}

	function resetFilters() {
		filters = emptyHandFilters();
		filterError = null;
		batchNotice = null;
		void load(null);
	}

	async function show(handId: string) {
		opening = handId;
		error = null;
		try {
			const detail = await fetchHand(handId);
			open = detail;
			syncBookmarkDraft(detail);
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			opening = null;
		}
	}

	function close() {
		open = null;
		syncBookmarkDraft(null);
		replaceState(resolve('/hands'), {});
	}

	function togglePresetTag(tag: string) {
		draftTags = toggleBookmarkTag(draftTags, tag);
		bookmarkNotice = null;
		bookmarkError = null;
	}

	function addCustomTag() {
		const trimmed = customTag.trim();
		if (!trimmed) return;
		if ([...trimmed].length > BOOKMARK_MAX_TAG_LENGTH) {
			bookmarkError = `Tags must be at most ${BOOKMARK_MAX_TAG_LENGTH} characters.`;
			return;
		}
		if (
			draftTags.length >= BOOKMARK_MAX_TAGS &&
			!draftTags.some((t) => t.toLowerCase() === trimmed.toLowerCase())
		) {
			bookmarkError = `At most ${BOOKMARK_MAX_TAGS} tags are allowed.`;
			return;
		}
		if (!draftTags.some((t) => t.toLowerCase() === trimmed.toLowerCase())) {
			draftTags = [...draftTags, trimmed];
		}
		customTag = '';
		bookmarkNotice = null;
		bookmarkError = null;
	}

	function updateRowBookmark(
		handId: string,
		bookmark: { tags: string[]; note: string } | undefined
	) {
		hands = hands.map((row) => (row.hand_id === handId ? { ...row, bookmark } : row));
	}

	async function saveBookmark() {
		if (!open || bookmarkSaving) return;
		if ([...draftNote].length > BOOKMARK_MAX_NOTE_LENGTH) {
			bookmarkError = `Note must be at most ${BOOKMARK_MAX_NOTE_LENGTH} characters.`;
			return;
		}
		bookmarkSaving = true;
		bookmarkError = null;
		bookmarkNotice = null;
		try {
			const saved = await saveHandBookmark(open.hand.hand_id, draftTags, draftNote);
			const nextBm = { tags: [...saved.tags], note: saved.note };
			open = { ...open, bookmark: nextBm };
			draftTags = [...saved.tags];
			draftNote = saved.note;
			updateRowBookmark(open.hand.hand_id, nextBm);
			bookmarkNotice = 'Bookmark saved.';
		} catch (e) {
			bookmarkError = e instanceof Error ? e.message : String(e);
		} finally {
			bookmarkSaving = false;
		}
	}

	async function removeBookmark() {
		if (!open || bookmarkSaving) return;
		bookmarkSaving = true;
		bookmarkError = null;
		bookmarkNotice = null;
		try {
			await deleteHandBookmark(open.hand.hand_id);
			const { bookmark: _removed, ...rest } = open;
			void _removed;
			open = rest;
			draftTags = [];
			draftNote = '';
			updateRowBookmark(open.hand.hand_id, undefined);
			bookmarkNotice = 'Bookmark removed.';
		} catch (e) {
			bookmarkError = e instanceof Error ? e.message : String(e);
		} finally {
			bookmarkSaving = false;
		}
	}

	async function copySingleExport() {
		if (!open || singleExporting) return;
		singleExporting = true;
		singleNotice = null;
		try {
			const file = await fetchHandExport(open.hand.hand_id, singleFormat);
			if (navigator.clipboard?.writeText) {
				await navigator.clipboard.writeText(file.text);
				singleNotice = `Copied ${EXPORT_SHORT_LABELS[singleFormat]} text.`;
			} else {
				singleNotice = 'Clipboard access is unavailable in this browser.';
			}
		} catch (e) {
			singleNotice = e instanceof Error ? e.message : String(e);
		} finally {
			singleExporting = false;
		}
	}

	async function downloadSingleExport() {
		if (!open || singleExporting) return;
		singleExporting = true;
		singleNotice = null;
		try {
			const file = await fetchHandExport(open.hand.hand_id, singleFormat);
			triggerDownload(file.text, file.filename, file.contentType);
			singleNotice = `Downloaded ${file.filename}.`;
		} catch (e) {
			singleNotice = e instanceof Error ? e.message : String(e);
		} finally {
			singleExporting = false;
		}
	}

	async function downloadBatchExport() {
		if (batchExporting) return;
		const dateProblem = filterDateError(filters);
		if (dateProblem) {
			filterError = dateProblem;
			return;
		}
		batchExporting = true;
		batchNotice = null;
		try {
			const file = await fetchHandsBatchExport(batchFormat, filters);
			triggerDownload(file.text, file.filename, file.contentType);
			batchNotice = `Downloaded ${file.filename}.`;
		} catch (e) {
			batchNotice = e instanceof Error ? e.message : String(e);
		} finally {
			batchExporting = false;
		}
	}

	onMount(() => {
		const wanted = new URLSearchParams(location.search).get('hand');
		void load(null, true).then(() => {
			if (wanted) void show(wanted);
		});
	});
</script>

<svelte:head>
	<title>Your hands · RiverMind Poker</title>
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto grid max-w-[900px] gap-8 p-8 text-mist lt-600:p-4">
	<section class="ui-panel intro {panel}">
		<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
			<h2 class="text-l text-gold text-shadow-ink">Your hands</h2>
			<button
				type="button"
				class={['ui-btn small import-toggle', importOpen && 'blue']}
				aria-expanded={importOpen}
				aria-controls="external-hand-import"
				onclick={() => (importOpen = !importOpen)}
			>
				{importOpen ? 'Hide external import' : 'Import external hand'}
			</button>
		</div>
		<p>
			Every hand you were dealt into, newest first. Filter, bookmark and export your own hands, or
			open one to step through every street and decision. Folded and mucked hands stay hidden.
			<a class="text-gold-light" href={resolve('/fairness')}>How dealing works</a>
		</p>
	</section>

	{#if importOpen}
		<section
			id="external-hand-import"
			class="ui-panel external-import grid gap-4 {panel}"
			aria-label={EPHEMERAL_IMPORT_TITLE}
		>
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<h3 class="text-m text-gold text-shadow-ink">{EPHEMERAL_IMPORT_TITLE}</h3>
				<span class="tag bg-ink px-2 text-xs text-paper-shade">Never saved (Q-18)</span>
			</div>
			<p class="text-s text-paper-shade">{EPHEMERAL_IMPORT_PRIVACY}</p>
			<form
				class="grid gap-3"
				onsubmit={(e) => {
					e.preventDefault();
					void runImport(null);
				}}
			>
				<label class="grid gap-1">
					<span class="text-xs text-paper-shade">Paste PokerStars or PHH hand history</span>
					<textarea
						class="ui-field min-h-[120px] w-full font-mono text-xs"
						name="external_hand"
						placeholder="Paste a PokerStars hand history or PHH TOML hand..."
						bind:value={importText}></textarea>
				</label>
				<div class="flex flex-wrap items-center gap-3">
					<button
						type="submit"
						class="ui-btn small blue"
						disabled={importBusy || !importText.trim()}
					>
						{importBusy ? 'Parsing & solving…' : 'Parse & study'}
					</button>
					{#if importText || importedHand}
						<button type="button" class="ui-btn small" disabled={importBusy} onclick={clearImport}>
							Clear
						</button>
					{/if}
				</div>
			</form>
			{#if importError}
				<p class="text-s text-red-light" role="alert">{importError}</p>
			{/if}
			{#if importedHand && importedDetail}
				<div class="imported-study ui-inset grid gap-4 px-5 py-4">
					<div class="flex flex-wrap items-baseline justify-between gap-2 text-s">
						<strong class="text-gold-light">
							{importedHand.parsed.table_name ?? 'External hand'} ({importedHand.parsed.format.toUpperCase()})
						</strong>
						<span class="text-xs text-paper-shade">
							{importedHand.parsed.player_count} players · {importedHand.parsed.pot_type.replace(
								/_/g,
								' '
							)}
						</span>
					</div>
					<p class="text-xs text-haze" role="status">{importedHand.notice}</p>
					{#if importedHand.parsed.warnings.length}
						<ul class="grid list-disc gap-1 pl-4 text-xs text-gold">
							{#each importedHand.parsed.warnings as warn, wi (wi)}
								<li>{warn}</li>
							{/each}
						</ul>
					{/if}
					{#if importedHand.spots.length > 0}
						<div class="flex flex-wrap items-center gap-2" role="group" aria-label="Study spots">
							<span class="text-xs text-paper-shade">Postflop spots:</span>
							{#each importedHand.spots as spot, idx (idx)}
								<button
									type="button"
									class="ui-btn small choice"
									aria-pressed={importedSpotIdx === idx}
									disabled={importBusy}
									onclick={() => {
										importedSpotIdx = idx;
										if (spot.solvable_heads_up) void runImport(idx);
									}}
								>
									{spot.street_summary}
									{#if !spot.solvable_heads_up}
										(unsolvable)
									{/if}
								</button>
							{/each}
						</div>
					{/if}
					<HandReplay detail={importedDetail} roomy ephemeral={true} />
					{#if importedAdvice}
						<div class="border-t-2 border-deep-slate pt-4">
							<CoachCard advice={importedAdvice} />
						</div>
					{/if}
				</div>
			{/if}
		</section>
	{/if}

	{#if stats}
		<section class="ui-panel stats {panel}" aria-label={STATS_TITLE}>
			<h2 class="mb-4 text-m text-gold text-shadow-ink">{STATS_TITLE}</h2>
			{#if stats.hands === 0}
				<p class="text-s">{NO_STATS}</p>
			{:else}
				<dl class="grid grid-cols-5 gap-4 lt-600:grid-cols-3">
					{#each lines as line (line.key)}
						<div class="ui-inset grid gap-1 px-4 py-3 text-center" title={line.about}>
							<dt class="text-s text-paper-shade">{line.label}</dt>
							<dd class="stat-{line.key} text-l text-paper">{line.value}</dd>
						</div>
					{/each}
				</dl>
			{/if}
			<p class="mt-4 text-s text-haze">
				{practice ? `${STATS_NOTE} ${practice}` : STATS_NOTE}
			</p>
			<p class="mt-4 flex flex-wrap gap-x-6 gap-y-2 text-s">
				<a class="more-stats text-gold-light" href={resolve('/stats')}>More stats and your graph</a>
				<a class="text-gold-light" href={resolve('/leaderboard')}>Leaderboards</a>
			</p>
		</section>
	{/if}

	{#if open}
		<section
			class="ui-panel detail {panel}"
			aria-label="Hand {open.hand.hand_no} at {open.hand.table_name}"
		>
			<div class="detail-top mb-3 flex min-w-0 flex-wrap items-center justify-between gap-4">
				<h3 class="min-w-0 truncate text-m text-gold text-shadow-ink">
					{open.hand.table_name} · hand #{open.hand.hand_no}
				</h3>
				<button type="button" class="ui-btn small" onclick={close}>Close</button>
			</div>
			<p class="meta flex flex-wrap items-center gap-x-2 gap-y-1 text-s text-paper-shade">
				<span>
					{open.hand.practice ? 'Practice chips · ' : ''}{when(open.hand.at)} · Blinds {open.hand
						.small_blind}/{open.hand.big_blind} · Pot {open.hand.pot.toLocaleString('en-US')}
				</span>
				{#if open.bookmark}
					<span class="tag bg-amber-deep px-2 text-xs text-gold-light">Bookmarked</span>
					{#each open.bookmark.tags as btag (btag)}
						<span class="tag bg-ink px-2 text-xs text-paper-shade">{btag}</span>
					{/each}
				{/if}
			</p>

			<div
				class="export-bar mt-4 flex min-w-0 flex-wrap items-center gap-2"
				role="group"
				aria-label="Export this hand"
			>
				<label class="sr-only" for="single-export-format">Hand export format</label>
				<select id="single-export-format" class="ui-field min-w-0 text-s" bind:value={singleFormat}>
					{#each EXPORT_FORMATS as fmt (fmt)}
						<option value={fmt}>{EXPORT_FORMAT_LABELS[fmt]}</option>
					{/each}
				</select>
				<button
					type="button"
					class="ui-btn small"
					disabled={singleExporting}
					onclick={copySingleExport}
				>
					Copy hand
				</button>
				<button
					type="button"
					class="ui-btn small"
					disabled={singleExporting}
					onclick={downloadSingleExport}
				>
					Download hand
				</button>
				{#if singleNotice}
					<span class="text-s text-gold-light">{singleNotice}</span>
				{/if}
			</div>

			<div class="my-6">
				<HandReplay detail={open} roomy {lifelikeAvailable} />
			</div>

			<div
				class="bookmark-editor ui-inset mt-6 grid gap-3 p-4"
				role="group"
				aria-label="Study bookmark"
			>
				<div class="flex min-w-0 flex-wrap items-baseline justify-between gap-2">
					<h4 class="text-m text-gold-light text-shadow-ink">Study bookmark</h4>
					<span class="text-xs text-paper-shade">
						Private to you · up to {BOOKMARK_MAX_TAGS} tags
					</span>
				</div>
				<div class="flex min-w-0 flex-wrap gap-2" role="group" aria-label="Preset tags">
					{#each BOOKMARK_PRESET_TAGS as preset (preset)}
						{@const selected = draftTags.some((t) => t.toLowerCase() === preset.toLowerCase())}
						<button
							type="button"
							class="ui-btn small choice px-3"
							aria-pressed={selected}
							onclick={() => togglePresetTag(preset)}
						>
							{preset}
						</button>
					{/each}
					{#each customDraftTags as ctag (ctag)}
						<button
							type="button"
							class="ui-btn small choice px-3"
							aria-pressed="true"
							onclick={() => togglePresetTag(ctag)}
						>
							{ctag} ×
						</button>
					{/each}
				</div>
				<div class="flex min-w-0 flex-wrap items-center gap-2">
					<label class="sr-only" for="custom-bookmark-tag">Custom tag</label>
					<input
						id="custom-bookmark-tag"
						type="text"
						class="ui-field min-w-0 flex-1 text-s"
						placeholder="Add custom tag"
						maxlength={BOOKMARK_MAX_TAG_LENGTH}
						bind:value={customTag}
						onkeydown={(e) => {
							if (e.key === 'Enter') {
								e.preventDefault();
								addCustomTag();
							}
						}}
					/>
					<button
						type="button"
						class="ui-btn small"
						disabled={!customTag.trim() || draftTags.length >= BOOKMARK_MAX_TAGS}
						onclick={addCustomTag}
					>
						Add tag
					</button>
				</div>
				<div class="grid gap-1">
					<div class="flex min-w-0 flex-wrap items-baseline justify-between gap-2 text-s">
						<label class="text-paper-shade" for="bookmark-note">Private study note</label>
						<span class="text-xs text-haze">{noteChars} / {BOOKMARK_MAX_NOTE_LENGTH}</span>
					</div>
					<textarea
						id="bookmark-note"
						class="ui-field w-full min-w-0 py-2 text-s"
						rows="3"
						maxlength={BOOKMARK_MAX_NOTE_LENGTH}
						placeholder="Why this spot mattered, range thoughts, or what to review…"
						bind:value={draftNote}></textarea>
				</div>
				<div class="flex min-w-0 flex-wrap items-center gap-2">
					<button
						type="button"
						class="ui-btn small gold"
						disabled={bookmarkSaving}
						onclick={saveBookmark}
					>
						{bookmarkSaving ? 'Saving…' : open.bookmark ? 'Update bookmark' : 'Save bookmark'}
					</button>
					{#if open.bookmark}
						<button
							type="button"
							class="ui-btn small red"
							disabled={bookmarkSaving}
							onclick={removeBookmark}
						>
							Remove bookmark
						</button>
					{/if}
					{#if bookmarkNotice}
						<span class="text-s text-green-light">{bookmarkNotice}</span>
					{/if}
				</div>
				{#if bookmarkError}
					<p class="text-s text-red-light" role="alert">{bookmarkError}</p>
				{/if}
			</div>

			<h4 class="mt-8 mb-4 text-m text-gold-light text-shadow-ink">Hand history</h4>
			<!-- It scrolls, so the keyboard can reach it to scroll it (P6.6): a scrolling region
			     is the one place a non-interactive element takes the tab order. -->
			<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
			<pre
				role="region"
				aria-label="Hand history"
				tabindex="0"
				class="ui-inset max-h-[420px] overflow-auto p-5 text-s leading-[1.5] wrap-anywhere whitespace-pre-wrap text-paper">{open.text}</pre>
		</section>
	{/if}

	<section class="ui-panel studio {panel}" aria-label="Filter and export">
		<div class="mb-4 flex min-w-0 flex-wrap items-center justify-between gap-3">
			<div class="flex min-w-0 flex-wrap items-center gap-2">
				<h3 class="text-m text-gold text-shadow-ink">Filter &amp; export</h3>
				{#if activeCount > 0}
					<span class="tag bg-ink px-2 text-xs text-gold-light">{activeCount} active</span>
				{/if}
			</div>
			<div
				class="flex min-w-0 flex-wrap items-center gap-2"
				role="group"
				aria-label="Personal batch export"
			>
				<label class="sr-only" for="batch-export-format">Batch export format</label>
				<select id="batch-export-format" class="ui-field min-w-0 text-s" bind:value={batchFormat}>
					{#each EXPORT_FORMATS as fmt (fmt)}
						<option value={fmt}>{EXPORT_FORMAT_LABELS[fmt]}</option>
					{/each}
				</select>
				<button
					type="button"
					class="ui-btn small"
					disabled={batchExporting || loading}
					onclick={downloadBatchExport}
				>
					{batchExporting ? 'Exporting…' : 'Download filtered'}
				</button>
			</div>
		</div>

		<form class="grid gap-3" onsubmit={applyFilters}>
			<div class="grid grid-cols-4 gap-3 lt-800:grid-cols-2 lt-460:grid-cols-1">
				<div class="grid min-w-0 gap-1">
					<label class="text-xs text-paper-shade" for="filter-kind">Format</label>
					<select
						id="filter-kind"
						class="ui-field w-full min-w-0 text-s"
						bind:value={filters.kind}
						onchange={() => applyFilters()}
					>
						<option value="">All formats</option>
						<option value="cash">Cash</option>
						<option value="tournament">Tournament</option>
						<option value="practice">Practice</option>
					</select>
				</div>
				<div class="grid min-w-0 gap-1">
					<label class="text-xs text-paper-shade" for="filter-result">Result</label>
					<select
						id="filter-result"
						class="ui-field w-full min-w-0 text-s"
						bind:value={filters.result}
						onchange={() => applyFilters()}
					>
						<option value="">Any result</option>
						<option value="won">Won</option>
						<option value="lost">Lost</option>
						<option value="big">Big pots (≥20 BB)</option>
					</select>
				</div>
				<div class="grid min-w-0 gap-1">
					<label class="text-xs text-paper-shade" for="filter-bookmarked">Bookmarks</label>
					<select
						id="filter-bookmarked"
						class="ui-field w-full min-w-0 text-s"
						bind:value={filters.bookmarked}
						onchange={() => applyFilters()}
					>
						<option value="">All hands</option>
						<option value="true">Bookmarked only</option>
						<option value="false">Not bookmarked</option>
					</select>
				</div>
				<div class="grid min-w-0 gap-1">
					<label class="text-xs text-paper-shade" for="filter-opponent">Opponent</label>
					<input
						id="filter-opponent"
						type="search"
						class="ui-field w-full min-w-0 text-s"
						placeholder="Player or bot"
						maxlength="64"
						bind:value={filters.opponent}
					/>
				</div>
			</div>

			{#if moreFilters}
				<div
					class="grid grid-cols-4 gap-3 border-t-2 border-slate pt-3 lt-800:grid-cols-2 lt-460:grid-cols-1"
				>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-stakes">Stakes</label>
						<select
							id="filter-stakes"
							class="ui-field w-full min-w-0 text-s"
							bind:value={filters.stakes}
							onchange={() => applyFilters()}
						>
							<option value="">Any stakes</option>
							{#each stakesOptions as s (s)}
								<option value={s}>{s}</option>
							{/each}
						</select>
					</div>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-seats">Seats</label>
						<select
							id="filter-seats"
							class="ui-field w-full min-w-0 text-s"
							bind:value={filters.seats}
							onchange={() => applyFilters()}
						>
							<option value="">Any size</option>
							{#each SEAT_COUNTS as count (count)}
								<option value={String(count)}>{count}-max</option>
							{/each}
						</select>
					</div>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-position">Position</label>
						<select
							id="filter-position"
							class="ui-field w-full min-w-0 text-s"
							bind:value={filters.position}
							onchange={() => applyFilters()}
						>
							<option value="">Any position</option>
							{#each HAND_POSITIONS as pos (pos)}
								<option value={pos}>{pos}</option>
							{/each}
						</select>
					</div>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-showdown">Showdown</label>
						<select
							id="filter-showdown"
							class="ui-field w-full min-w-0 text-s"
							bind:value={filters.showdown}
							onchange={() => applyFilters()}
						>
							<option value="">Any ending</option>
							<option value="true">Showdown only</option>
							<option value="false">No showdown</option>
						</select>
					</div>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-tag">Bookmark tag</label>
						<input
							id="filter-tag"
							type="text"
							list="bookmark-tag-presets"
							class="ui-field w-full min-w-0 text-s"
							placeholder="Bluff, Cooler…"
							maxlength={BOOKMARK_MAX_TAG_LENGTH}
							bind:value={filters.tag}
						/>
						<datalist id="bookmark-tag-presets">
							{#each BOOKMARK_PRESET_TAGS as preset (preset)}
								<option value={preset}></option>
							{/each}
						</datalist>
					</div>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-from">From date</label>
						<input
							id="filter-from"
							type="date"
							class="ui-field w-full min-w-0 text-s"
							bind:value={filters.fromDate}
							onchange={() => applyFilters()}
						/>
					</div>
					<div class="grid min-w-0 gap-1">
						<label class="text-xs text-paper-shade" for="filter-to">To date</label>
						<input
							id="filter-to"
							type="date"
							class="ui-field w-full min-w-0 text-s"
							bind:value={filters.toDate}
							onchange={() => applyFilters()}
						/>
					</div>
				</div>
			{/if}

			<div class="flex min-w-0 flex-wrap items-center gap-2">
				<button type="submit" class="ui-btn small blue" disabled={loading}>Apply filters</button>
				<button
					type="button"
					class="ui-btn small"
					aria-expanded={moreFilters}
					onclick={() => (moreFilters = !moreFilters)}
				>
					{moreFilters
						? 'Fewer filters'
						: advancedCount > 0
							? `More filters (${advancedCount})`
							: 'More filters'}
				</button>
				{#if activeCount > 0}
					<button type="button" class="ui-btn small" onclick={resetFilters}>Clear filters</button>
				{/if}
				{#if batchNotice}
					<span class="text-s text-gold-light">{batchNotice}</span>
				{/if}
			</div>
			{#if filterError}
				<p class="text-s text-red-light" role="alert">{filterError}</p>
			{/if}
		</form>
	</section>

	<section class="ui-panel list {panel}" aria-label="Hands">
		{#if error}<p class="error mb-4 text-red-light" role="alert">{error}</p>{/if}
		{#if hands.length === 0 && !loading && !error}
			{#if activeCount > 0}
				<p>No hands match the current filters. Clear or widen a filter to see more hands.</p>
			{:else}
				<p>
					No hands yet. <a class="text-gold-light" href={resolve('/')}>Sit down at a table</a> and they
					will appear here.
				</p>
			{/if}
		{:else}
			<ol class="mb-6 grid gap-3">
				{#each hands as hand (hand.hand_id)}
					<li class="row ui-inset">
						<button
							type="button"
							class="open group grid w-full cursor-pointer grid-cols-[minmax(0,1fr)_auto_90px] items-center gap-x-6 px-4 py-3 text-left lt-460:grid-cols-[minmax(0,1fr)_auto_64px] lt-460:gap-x-3"
							aria-current={open?.hand.hand_id === hand.hand_id ? 'true' : undefined}
							disabled={opening !== null}
							onclick={() => show(hand.hand_id)}
						>
							<span
								class="title col-1 row-1 truncate group-hover:text-gold-light lt-460:line-clamp-2 lt-460:whitespace-normal group-focus-visible:text-gold-light group-aria-[current=true]:text-gold-light"
							>
								{hand.table_name} · hand #{hand.hand_no}
							</span>
							<!-- The tag and the time each stay whole: on a phone the time goes under the tag. -->
							<span
								class="when col-1 row-2 flex flex-wrap items-center gap-x-2 gap-y-1 text-s text-paper-shade"
							>
								{#if hand.practice}<span class="tag gold first bg-gold px-3 text-s text-ink">
										Practice
									</span>{/if}{#if hand.tournament}<span
										class="tag bg-ink px-2 text-xs text-violet-light"
									>
										Tournament
									</span>{/if}{#if hand.bookmark}<span
										class="bookmark-badge tag bg-amber-deep px-2 text-xs text-gold-light"
									>
										Saved
									</span>{#each hand.bookmark.tags.slice(0, 3) as btag (btag)}<span
											class="tag bg-slate px-2 text-xs text-paper-shade"
										>
											{btag}
										</span>{/each}{#if hand.bookmark.tags.length > 3}<span
											class="text-xs text-haze"
										>
											+{hand.bookmark.tags.length - 3}
										</span>{/if}{/if}<span class="whitespace-nowrap">{when(hand.at)}</span>
							</span>
							<span class="cards card-peek col-2 row-[1/3]" aria-hidden="true">
								{#each hand.cards as card (`${card.rank}${card.suit}`)}<TableCard {card} />{/each}
							</span>
							<span class="net col-3 row-[1/3] text-right {tone(hand.net)}">
								{signed(hand.net)}
							</span>
						</button>
					</li>
				{/each}
			</ol>
			{#if more}
				<button
					type="button"
					class="ui-btn"
					disabled={loading}
					onclick={() => load(hands.at(-1)?.hand_id ?? null)}
				>
					Older hands
				</button>
			{/if}
		{/if}
		{#if loading}<p role="status">Loading hands…</p>{/if}
	</section>
</main>
