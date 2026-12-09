<script lang="ts">
	import { resolve } from '$app/paths';
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { RUNOUT_BEAT } from '../engine/runout.ts';
	import ConnectionStatus from '../components/ConnectionStatus.svelte';
	import type {
		AutoRebuyMode,
		BotOption,
		HandDetail,
		RelationKind,
		ReportReason,
		TableView
	} from '../protocol-v2.ts';
	import ActionPanel from './ActionPanel.svelte';
	import {
		askFriendByRef,
		fetchConfig,
		fetchDrillProgress,
		fetchHand,
		fetchPracticeCoach,
		fetchTournamentDetail,
		findHand,
		listTournaments,
		recordDrillProgress,
		reenterTournament
	} from './api.ts';
	import { formatAmount, formatBlinds, potLines } from './bet.ts';
	import CoachCard from './CoachCard.svelte';
	import {
		COACH_SETUP_NOTE,
		COACH_TITLE,
		EMPTY_COACH_STATS,
		RATING_LABELS,
		coachStatsLine,
		recordCoachRating,
		type CoachSessionStats
	} from './coach.ts';
	import {
		ALL_DRILLS,
		isAllDrillId,
		masteryStatus,
		type AllDrillId,
		type DeepCoachAdvice,
		type DrillProgressRecord,
		type PracticeStackBb
	} from './coach-studio.ts';
	import type { TableConnection } from './connection.svelte.ts';
	import { chipFor } from './faces.ts';
	import { cardKey, formatMadeHand, showdownHighlight } from './hand-name.ts';
	import { botsFor, inviteLink as inviteLinkFor } from './lobby.ts';
	import {
		autoRebuyBadge,
		effectiveMinBuyIn as effectiveMinBuyInAt,
		isRatHoled as isRatHoledAt,
		rabbitStreetLabel,
		ratHoleNotice,
		runItTwiceLines
	} from './cash-home.ts';
	import FriendInviteList from './FriendInviteList.svelte';
	import HandReplay from './HandReplay.svelte';
	import { betClass, clockLeft, placeClass, sideClass } from './layout.ts';
	import {
		EMPTY_SEAT_TEXT,
		actionBadge,
		buyInHint,
		busted as bustedAt,
		canMuckCards,
		canShowCards,
		chips,
		dealtIn as dealtInAt,
		dockLine,
		emptySeat as emptyAt,
		handLine,
		hasSeatRoom,
		inHand as inHandAt,
		joinLine,
		leaveWarning,
		myTurn as myTurnAt,
		nameOf as nameAt,
		noHandText,
		pendingRebuyText,
		rebuyRoom as rebuyRoomAt,
		refillText,
		reviewable as reviewableAt,
		richLogLines,
		runoutBoards,
		runoutLog,
		runoutView,
		seatPotContribution,
		spokenEvent,
		timeBankText,
		turnText,
		type ActionBadge,
		type LeaveWarning
	} from './table.ts';
	import NlSeat from './NlSeat.svelte';
	import NlVoice from './NlVoice.svelte';
	import {
		offersPreActions,
		preActionStillValid,
		resolveSafePreAction,
		safePreActionOptions,
		sameSafePreAction,
		type SafePreAction
	} from './preaction.ts';
	import { preferences } from './preferences.svelte.ts';
	import SettingsPanel from './SettingsPanel.svelte';
	import TournamentPanel from './TournamentPanel.svelte';
	import {
		buyInChoice,
		clockText,
		hudStatusBadge,
		liveTableMetrics,
		seatBountyMap,
		tableToFollow,
		tournamentTag,
		type TournamentDetailResponse
	} from './tournament.ts';
	import { cueForEvents, play } from './sounds.ts';
	import { REACTIONS, REPORT_REASONS, VOICE_REPORT_NOTE, relationText } from './safety.ts';
	import {
		isNamedAccount,
		MAX_NOTE_LENGTH,
		NOTE_TAG_META,
		noteCharCount,
		PLAYER_NOTE_TAGS,
		type PlayerNoteTag
	} from './notes.ts';
	import { playerNotes } from './notes.svelte.ts';
	import { TabAlert } from './tab-alert.ts';
	import TableCard from './TableCard.svelte';
	import { tableThemeCardUrls } from './theme-cards.ts';
	import { TableVoice } from './voice.svelte.ts';
	import './seat-places.css';

	let {
		view: live,
		connection,
		compact = false,
		focused = true,
		voiceEnabled = true,
		manageTabAlert = true,
		hasSwitcher = false,
		onfocus,
		onaddtable
	}: {
		view: TableView;
		connection: TableConnection;
		/** Compact tile layout for desktop 2-up / 2×2 multi-tabling (P13.4). */
		compact?: boolean;
		/** Whether this table receives keyboard shortcuts and focus highlight in tile mode. */
		focused?: boolean;
		/** Whether this table may join/run E2E table voice (strictly one table at a time, D-15). */
		voiceEnabled?: boolean;
		/** Manage browser tab title alert directly (false when parent aggregates multi-table turns). */
		manageTabAlert?: boolean;
		/** True when the multi-table switcher strip sits above this table on phone. */
		hasSwitcher?: boolean;
		/** Called when the user interacts with this tile to focus it. */
		onfocus?: () => void;
		/** Optional callback to open the lobby and add another table (up to 4). */
		onaddtable?: () => void;
	} = $props();

	// An all-in runout a street at a time (P6A.16). The engine deals the rest of the
	// board in the step that ends the hand, so the view that arrives is already over:
	// the table shows it as it stood after the last action, with the shown hands up,
	// then each street a beat apart, and the result last. The server waits the beats
	// out before the next deal. Only a hand seen under way is staged, and the next
	// hand's view ends it at once.
	let runout = $state<{ hand: number; board: number } | null>(null);
	let runoutTimers: ReturnType<typeof setTimeout>[] = [];
	let openHand: number | null = null;
	$effect(() => {
		const hand = live.hand;
		if (hand === null || hand.result === null) {
			openHand = hand?.hand_no ?? null;
			return;
		}
		if (openHand !== hand.hand_no) return;
		openHand = null;
		// Run It Twice renders both completed boards side-by-side immediately.
		if (hand.second_board?.length) return;
		const boards = runoutBoards(live);
		if (!boards.length) return;
		const handNo = hand.hand_no;
		untrack(() => {
			for (const timer of runoutTimers) clearTimeout(timer);
			runout = { hand: handNo, board: boards[0] };
			runoutTimers = [...boards.slice(1), null].map((board, i) =>
				setTimeout(
					() => (runout = board === null ? null : { hand: handNo, board }),
					(i + 1) * RUNOUT_BEAT * 1000
				)
			);
		});
	});
	onDestroy(() => runoutTimers.forEach(clearTimeout));
	const activeRunout = $derived(runout !== null && live.hand?.hand_no === runout.hand);
	const view = $derived(activeRunout ? runoutView(live, runout!.board) : live);

	// Table voice (P4C.6, D-15): offered to people seated with someone else, never at
	// practice tables, and strictly scoped to one active table at a time when multi-tabling.
	const voice = new TableVoice();
	$effect(() => {
		if (voiceEnabled) voice.update(view, connection.relations);
		else voice.leave();
	});
	onDestroy(() => voice.destroy());
	$effect(() => {
		if (voiceEnabled && typeof window !== 'undefined') {
			(window as unknown as { rivermindVoice?: () => unknown }).rivermindVoice = () =>
				voice.diagnostics();
		}
	});

	// Fetch the faces, active back and felt-matched slot, so no card pops in mid-deal.
	$effect(() => {
		for (const src of tableThemeCardUrls(preferences.back, preferences.deck, preferences.felt))
			new Image().src = src;
	});

	// All bar popovers are strictly mutually exclusive (P12.2).
	let settingsOpen = $state(false);
	/** The button that opened them: the bar's, or on a phone the hand log's. */
	let settingsOpener: HTMLElement | null = null;
	let tournamentOpen = $state(false);
	let tournamentOpener: HTMLElement | null = null;
	let sharing = $state(false);
	let sharingOpener: HTMLElement | null = null;
	let hostOpen = $state(false);
	let hostOpener: HTMLElement | null = null;
	let kickConfirmSeat = $state<number | null>(null);
	let leaveConfirm = $state<LeaveWarning>(null);
	let leaveOpener: HTMLElement | null = null;
	let dealOpen = $state(false);
	let dealCopied = $state(false);

	function closePopovers() {
		settingsOpen = false;
		coachOpen = false;
		tournamentOpen = false;
		sharing = false;
		hostOpen = false;
		kickConfirmSeat = null;
		picked = null;
		leaveConfirm = null;
	}

	function toggleSettings(event: MouseEvent) {
		settingsOpener = event.currentTarget as HTMLElement;
		const next = !settingsOpen;
		closePopovers();
		settingsOpen = next;
		if (settingsOpen) giveKeys('#table-settings');
	}
	function closeSettings() {
		settingsOpen = false;
		settingsOpener?.focus({ preventScroll: true });
	}

	// A tournament's level, clock, prizes and places (P11.6), opened from the bar, and by
	// itself once the tournament is over.
	let resultsShown: string | null = null;
	$effect(() => {
		const t = view.tournament;
		if (t?.status === 'finished' && resultsShown !== view.table_id) {
			resultsShown = view.table_id;
			closePopovers();
			tournamentOpen = true;
		}
	});
	// A multi-table tournament moved the player to another of its tables: follow them there.
	$effect(() => {
		const next = tableToFollow(view.tournament, view.table_id);
		if (next !== null) connection.watch(next);
	});

	// Always-visible live tournament HUD, railbird ID and PKO seat bounties (P16.1, P16.2).
	let resolvedTournamentId = $state<string | null>(null);
	let tourneyDetail = $state<TournamentDetailResponse | null>(null);
	let tourneyDockBusy = $state(false);
	let tourneyDockError = $state('');
	let tourneyLastFetchAt = 0;
	let tourneyFetchSeq = 0;
	let tourneyResolvedForTable: string | null = null;

	async function resolveTournamentId(tableId: string, isMtt: boolean): Promise<string> {
		if (!isMtt) return tableId;
		if (tourneyResolvedForTable === tableId && resolvedTournamentId) {
			return resolvedTournamentId;
		}
		try {
			const all = await listTournaments();
			const match = all.find(
				(t) =>
					t.tournament?.kind === 'mtt' &&
					(t.tournament.your_table === tableId || t.tournament.table_ids?.includes(tableId))
			);
			const id = match?.table_id ?? tableId;
			tourneyResolvedForTable = tableId;
			resolvedTournamentId = id;
			return id;
		} catch {
			return tableId;
		}
	}

	async function refreshTourneyDetail(force = false): Promise<void> {
		const t = live.tournament;
		if (!t) {
			tourneyDetail = null;
			resolvedTournamentId = null;
			tourneyResolvedForTable = null;
			return;
		}
		const nowMs = Date.now();
		if (!force && nowMs - tourneyLastFetchAt < 1500) return;
		tourneyLastFetchAt = nowMs;
		const seq = ++tourneyFetchSeq;
		const id = await resolveTournamentId(live.table_id, t.kind === 'mtt');
		if (seq !== tourneyFetchSeq) return;
		try {
			const data = await fetchTournamentDetail(id, live.invite);
			if (seq === tourneyFetchSeq) {
				tourneyDetail = data;
				resolvedTournamentId = data.id;
			}
		} catch {
			// Fall back smoothly to TableView tournament fields until next poll.
		}
	}

	$effect(() => {
		const t = live.tournament;
		const tableId = live.table_id;
		if (!t) {
			tourneyDetail = null;
			resolvedTournamentId = null;
			tourneyResolvedForTable = null;
			return;
		}
		if (t.kind !== 'mtt') {
			resolvedTournamentId = tableId;
			tourneyResolvedForTable = tableId;
		}
		void refreshTourneyDetail(true);
		const timer = setInterval(() => {
			if (document.hidden) return;
			const status = live.tournament?.status;
			if (status === 'finished' || status === 'cancelled') return;
			void refreshTourneyDetail(false);
		}, 5000);
		return () => clearInterval(timer);
	});

	$effect(() => {
		const t = live.tournament;
		if (!t) return;
		// Refresh live standings, bubble/ITM status and PKO bounties on hand/level/elimination changes.
		void live.hand?.hand_no;
		void t.level;
		void t.left;
		void t.status;
		untrack(() => {
			void refreshTourneyDetail(false);
		});
	});

	const HUD_BADGE_TONE: Record<'break' | 'h4h' | 'bubble' | 'itm', string> = {
		break: 'border-blue-light bg-blue-deep text-blue-light',
		h4h: 'border-gold bg-amber-deep text-gold-light',
		bubble: 'border-gold bg-amber-deep text-gold-light',
		itm: 'border-green-light bg-green-deep text-green-light'
	};

	async function reentryFromDock(): Promise<void> {
		if (tourneyDockBusy) return;
		tourneyDockBusy = true;
		tourneyDockError = '';
		try {
			const res = await reenterTournament(resolvedTournamentId ?? view.table_id);
			void connection.refreshBalance();
			void refreshTourneyDetail(true);
			connection.watch(res.table_id);
		} catch (e) {
			tourneyDockError = e instanceof Error ? e.message : String(e);
		} finally {
			tourneyDockBusy = false;
		}
	}

	function toggleTournament(event: MouseEvent) {
		tournamentOpener = event.currentTarget as HTMLElement;
		const next = !tournamentOpen;
		closePopovers();
		tournamentOpen = next;
		if (tournamentOpen) giveKeys('#table-tournament');
	}
	function closeTournament() {
		tournamentOpen = false;
		tournamentOpener?.focus({ preventScroll: true });
	}

	function toggleSharing(event: MouseEvent) {
		sharingOpener = event.currentTarget as HTMLElement;
		const next = !sharing;
		closePopovers();
		sharing = next;
		if (sharing) giveKeys(inviteLink ? '.share input' : '#table-share');
	}
	function closeSharing() {
		sharing = false;
		sharingOpener?.focus({ preventScroll: true });
	}

	function toggleHost(event: MouseEvent) {
		if (!isPrivateHost) return;
		hostOpener = event.currentTarget as HTMLElement;
		const next = !hostOpen;
		closePopovers();
		hostOpen = next;
		if (hostOpen) giveKeys('#table-host');
	}
	function closeHost() {
		hostOpen = false;
		kickConfirmSeat = null;
		hostOpener?.focus({ preventScroll: true });
	}

	function requestLeave(event: MouseEvent) {
		const warning = leaveWarning(view);
		if (!warning) {
			connection.leave();
			return;
		}
		leaveOpener = event.currentTarget as HTMLElement;
		const next = leaveConfirm === null ? warning : null;
		closePopovers();
		leaveConfirm = next;
		if (leaveConfirm !== null) giveKeys('#table-leave');
	}
	function closeLeave() {
		leaveConfirm = null;
		leaveOpener?.focus({ preventScroll: true });
	}
	function confirmLeave() {
		leaveConfirm = null;
		connection.leave();
	}

	async function copyCommitment() {
		const commitment = hand?.commitment;
		if (!commitment) return;
		try {
			await navigator.clipboard.writeText(commitment);
			dealCopied = true;
			setTimeout(() => (dealCopied = false), 2000);
		} catch {
			// The full commitment is visible to copy by hand.
		}
	}

	// Practice-only live strategy coach (P10.6, P15.3): strictly unavailable on wallet / multi-human tables.
	let coachOpen = $state(false);
	let coachOpener: HTMLElement | null = null;
	let liveCoach = $state(false);
	let coachAdvice = $state<DeepCoachAdvice | null>(null);
	let coachLoading = $state(false);
	let coachError = $state('');
	let coachStats = $state<CoachSessionStats>(EMPTY_COACH_STATS);
	let drillProgressById = $state<Partial<Record<AllDrillId, DrillProgressRecord>>>({});
	let drillProgressLoaded = false;
	/** Pending post-action feedback waiting for the server view to include our action. */
	let pendingFeedback = $state<{ handNo: number; actionIndex: number } | null>(null);
	let setupTableInitialized = '';
	$effect(() => {
		if (!view.practice) {
			coachOpen = false;
			liveCoach = false;
			coachAdvice = null;
			return;
		}
		if (view.setup && setupTableInitialized !== view.table_id) {
			setupTableInitialized = view.table_id;
			liveCoach = true;
		}
	});

	async function loadDrillProgress() {
		if (drillProgressLoaded) return;
		drillProgressLoaded = true;
		try {
			const data = await fetchDrillProgress();
			const map: Partial<Record<AllDrillId, DrillProgressRecord>> = {};
			for (const entry of data.drills) map[entry.id] = entry.progress;
			drillProgressById = map;
		} catch {
			drillProgressLoaded = false;
		}
	}

	// Fetch post-action feedback as soon as the server view confirms our action landed.
	$effect(() => {
		const target = pendingFeedback;
		const h = view.hand;
		if (!view.practice || !target || !h) return;
		if (h.hand_no !== target.handNo) {
			pendingFeedback = null;
			return;
		}
		if (h.actions.length <= target.actionIndex) return;
		pendingFeedback = null;
		void requestPracticeCoach(target.actionIndex);
	});

	function toggleCoach(event: MouseEvent) {
		if (!view.practice) return;
		coachOpener = event.currentTarget as HTMLElement;
		const next = !coachOpen;
		closePopovers();
		coachOpen = next;
		if (coachOpen) {
			giveKeys('#table-coach');
			void loadDrillProgress();
		}
	}
	function closeCoach() {
		coachOpen = false;
		coachOpener?.focus({ preventScroll: true });
	}

	async function requestPracticeCoach(actionIndex: number | null) {
		if (!view.practice) return;
		coachLoading = true;
		coachError = '';
		try {
			const advice = await fetchPracticeCoach(view.table_id, actionIndex);
			coachAdvice = advice;
			if (advice.verdict) {
				coachStats = recordCoachRating(coachStats, advice.verdict.rating);
				const activeDrill = view.setup?.kind === 'drill' ? view.setup.drill : null;
				if (activeDrill && isAllDrillId(activeDrill)) {
					const evLoss = advice.verdict.ev_loss_bb ?? null;
					recordDrillProgress(activeDrill, advice.verdict.rating, evLoss)
						.then((updated) => {
							const map: Partial<Record<AllDrillId, DrillProgressRecord>> = {};
							for (const entry of updated.drills) map[entry.id] = entry.progress;
							drillProgressById = map;
							drillProgressLoaded = true;
						})
						.catch(() => {
							// Keep local session accuracy working if persistence fails transiently.
						});
				}
			}
		} catch (e) {
			coachError = e instanceof Error ? e.message : String(e);
		} finally {
			coachLoading = false;
		}
	}

	async function startDrillFromTable(drill: AllDrillId) {
		if (!view.practice) return;
		coachError = '';
		coachAdvice = null;
		try {
			await connection.practiceSetup({
				kind: 'drill',
				drill,
				bot: opponent,
				seats: view.seats.length
			});
			liveCoach = true;
		} catch (e) {
			coachError = e instanceof Error ? e.message : String(e);
		}
	}

	async function repeatSetupSpot() {
		const setup = view.setup;
		if (!view.practice || !setup) return;
		coachError = '';
		coachAdvice = null;
		try {
			if (setup.kind === 'replay' && setup.source_hand_id && setup.source_action_index != null) {
				await connection.practiceSetup({
					kind: 'replay',
					bot: opponent,
					hand_id: setup.source_hand_id,
					action_index: setup.source_action_index,
					seats: view.seats.length
				});
			} else if (setup.kind === 'drill' && setup.drill && isAllDrillId(setup.drill)) {
				await connection.practiceSetup({
					kind: 'drill',
					drill: setup.drill,
					bot: opponent,
					seats: view.seats.length
				});
			}
		} catch (e) {
			coachError = e instanceof Error ? e.message : String(e);
		}
	}

	async function replayFromReview(
		actionIndex: number,
		bot?: string,
		stackBb?: PracticeStackBb | null
	) {
		if (!review) return;
		const handId = review.hand.hand_id;
		const handSeats = review.seats.length;
		review = null;
		coachAdvice = null;
		await connection.practiceSetup({
			kind: 'replay',
			...(bot ? { bot } : {}),
			hand_id: handId,
			action_index: actionIndex,
			seats: handSeats,
			...(stackBb ? { stack_bb: stackBb } : {})
		});
		liveCoach = true;
		closePopovers();
		coachOpen = true;
		giveKeys('#table-coach');
		void loadDrillProgress();
	}

	/**
	 * A menu opened from the bar or a seat takes the keyboard (P6.6): it stands in the bar,
	 * away from a button that opened it from a seat or the hand log, so Tab would not reach it.
	 */
	function giveKeys(selector: string) {
		void tick().then(() =>
			document.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true })
		);
	}

	// The keys (P6.5): voice's here, the table's in the action panel. The settings'
	// “Keyboard shortcuts” turns both off; a key let go always ends talking. Escape
	// closes a menu and gives the keyboard back to what opened it.
	function keydown(event: KeyboardEvent) {
		if (event.key === 'Escape' && leaveConfirm !== null) {
			closeLeave();
			return;
		}
		if (event.key === 'Escape' && settingsOpen) {
			closeSettings();
			return;
		}
		if (event.key === 'Escape' && tournamentOpen) {
			closeTournament();
			return;
		}
		if (event.key === 'Escape' && coachOpen) {
			closeCoach();
			return;
		}
		if (event.key === 'Escape' && sharing) {
			closeSharing();
			return;
		}
		if (event.key === 'Escape' && hostOpen) {
			closeHost();
			return;
		}
		if (event.key === 'Escape' && picked !== null) {
			closePlayer();
			return;
		}
		if (preferences.shortcuts && focused && voiceEnabled) voice.keydown(event);
	}

	// The turn clocks tick on the local clock, shifted to the server's.
	let localNow = $state(Date.now() / 1000);
	$effect(() => {
		const timer = setInterval(() => (localNow = Date.now() / 1000), 250);
		return () => clearInterval(timer);
	});
	const now = $derived(localNow - connection.clockOffset);

	const count = $derived(view.settings.seat_count);
	const mine = $derived(view.you.seat);
	const me = $derived(mine === null ? null : view.seats[mine]);
	const tournamentHrefId = $derived(resolvedTournamentId ?? view.table_id);
	const seatBounties = $derived(seatBountyMap(tourneyDetail, view.table_id));
	const fallbackTourneyMetrics = $derived(
		view.tournament ? liveTableMetrics(view.seats, mine) : null
	);
	const hudAvgStack = $derived(
		tourneyDetail?.average_stack ?? fallbackTourneyMetrics?.avgStack ?? 0
	);
	const hudRank = $derived(tourneyDetail?.viewer.rank ?? fallbackTourneyMetrics?.rank ?? null);
	const hudRemaining = $derived(
		tourneyDetail?.remaining_count ?? view.tournament?.left ?? fallbackTourneyMetrics?.count ?? 0
	);
	const hudBadge = $derived(hudStatusBadge(tourneyDetail));
	const hudIsBba = $derived(tourneyDetail?.ante_mode === 'bba');
	const hudCountdown = $derived.by(() => {
		const t = view.tournament;
		if (!t || t.status !== 'running') return null;
		if (tourneyDetail?.on_break && tourneyDetail.break_ends_at !== null) {
			return { label: `Break ${clockText(tourneyDetail.break_ends_at, now)}`, breakMode: true };
		}
		if (t.next_level_at !== null) {
			return { label: `Next ${clockText(t.next_level_at, now)}`, breakMode: false };
		}
		return null;
	});
	const hand = $derived(view.hand);
	const result = $derived(hand?.result ?? null);
	const inHand = $derived(inHandAt(view));
	const nameOf = (seat: number) => nameAt(view, seat);
	const fmt = (n: number) => formatAmount(n, view.settings.big_blind, preferences.displayInBb);
	const board = $derived(Array.from({ length: 5 }, (_, i) => hand?.board[i]));
	const secondBoard = $derived(
		hand?.second_board?.length ? Array.from({ length: 5 }, (_, i) => hand.second_board![i]) : null
	);
	const ritVote = $derived(hand?.run_it_twice_vote ?? null);
	const ritSecondsLeft = $derived(ritVote ? Math.max(0, Math.ceil(ritVote.deadline - now)) : 0);
	const ritRunLines = $derived(
		result?.runs && result.runs.length === 2 ? runItTwiceLines(result.runs, nameOf, fmt) : []
	);
	const rabbitHunt = $derived(hand?.rabbit_hunt ?? null);
	const rabbitCards = $derived(rabbitHunt?.cards ?? []);
	const canRabbitHunt = $derived(Boolean(view.you.can_rabbit_hunt && !inHand && !rabbitHunt));
	const isCashTable = $derived(!view.practice && !view.tournament);
	const isPrivateHost = $derived(view.private && isCashTable && Boolean(view.you.host));
	const seatRows = $derived(view.seats.map((info, seat) => ({ seat, info })));
	const lines = $derived(
		richLogLines(activeRunout ? runoutLog(connection.log) : connection.log, view, fmt)
	);
	const winners = $derived(
		result ? potLines(result, nameOf, fmt).map((text, i) => ({ key: i, text })) : []
	);
	const myTurn = $derived(myTurnAt(view));
	const canShow = $derived(canShowCards(view));
	const canMuck = $derived(canMuckCards(view, preferences.autoMuckLosing));
	const madeHand = $derived(
		me && !me.folded && me.cards && me.cards.length >= 2
			? formatMadeHand([...me.cards, ...(hand?.board ?? [])])
			: null
	);
	const hl = $derived(showdownHighlight(view));
	const bankReserve = $derived(timeBankText(view));
	const myTimeBank = $derived(
		view.settings.time_bank_seconds > 0 && view.you.time_bank !== null ? view.you.time_bank : null
	);

	// Acting ahead of the turn (P6.5, expanded in P13.1): one choice at a time, for this
	// hand only, taken once when the turn comes. `check` auto-cancels if bet into, and
	// `call-exact` auto-cancels if a raise increases the price. The boxes stand in the dock
	// where the action panel's sizes rise, never where Fold, Call or Raise land.
	let preAction = $state<SafePreAction | null>(null);
	let preHand = $state<number | null>(null);
	const offersPre = $derived(offersPreActions(view));
	const preOptions = $derived(safePreActionOptions(view, fmt));
	function choosePre(choice: SafePreAction, on: boolean) {
		preAction = on ? choice : sameSafePreAction(preAction, choice) ? null : preAction;
		preHand = hand?.hand_no ?? null;
	}
	$effect.pre(() => {
		if (preAction !== null && hand?.hand_no !== preHand) {
			preAction = null;
			return;
		}
		if (preAction !== null && !myTurn && offersPre && !preActionStillValid(preAction, view)) {
			preAction = null;
		}
	});

	// The turn's chime and a won pot's (P6.5), plus expanded soundscape cues & low-clock
	// ticks (P13.2); a turn a ticked box takes is silent. A screen reader hears the turn
	// too (P6.6), and the keyboard is given the action panel when it was in the dock.
	let heardTurn: number | null = null;
	let heardWin: number | null = null;
	let eventSoundSeq: number | null = null;
	let lastTickKey = '';
	$effect(() => {
		const legal = view.you.legal;
		const turn = view.turn;
		if (!myTurn || !legal || !turn || turn.seq === heardTurn) return;
		heardTurn = turn.seq;
		const choice = preAction;
		if (choice !== null) {
			preAction = null;
			const move = resolveSafePreAction(choice, legal);
			if (move !== null) {
				if (connection.connected && !connection.pending) connection.act(move);
				return;
			}
		}
		play('turn', preferences.sound, preferences.soundVolume);
		turnSpoken = { id: turn.seq, text: turnText(view) ?? '' };
		void tick().then(focusPanel);
	});
	$effect(() => {
		if (myTurn) return;
		turnSpoken = null;
		void tick().then(focusDock);
	});
	$effect(() => {
		if (!result || !hand || mine === null || heardWin === hand.hand_no) return;
		heardWin = hand.hand_no;
		if ((result.winnings[mine] ?? 0) > 0) play('win', preferences.sound, preferences.soundVolume);
	});
	$effect(() => {
		const log = activeRunout ? runoutLog(connection.log) : connection.log;
		const newest = log.at(-1)?.seq ?? null;
		if (newest === null) {
			if (!activeRunout) eventSoundSeq = null;
			return;
		}
		if (eventSoundSeq === null) {
			eventSoundSeq = newest;
			return;
		}
		if (newest <= eventSoundSeq) return;
		const fresh = log.filter((event) => event.seq > eventSoundSeq!);
		eventSoundSeq = newest;
		const cue = cueForEvents(fresh);
		if (cue && (!myTurn || cue === 'level_up'))
			play(cue, preferences.sound, preferences.soundVolume);
	});
	$effect(() => {
		if (!myTurn || !view.turn || !inHand) {
			lastTickKey = '';
			return;
		}
		const c = clockLeft(view.turn, now);
		const urgent = c.seconds > 0 && (c.bank ? c.seconds <= 10 : c.seconds <= 5);
		if (!urgent) return;
		const key = `${view.turn.seq}:${c.bank ? 'b' : 'a'}:${c.seconds}`;
		if (key !== lastTickKey) {
			lastTickKey = key;
			play('tick', preferences.sound, preferences.soundVolume);
		}
	});

	// Dynamic browser tab title & favicon alert when tabbed away on the viewer's turn (P13.2).
	const tabAlert = new TabAlert();
	$effect(() => {
		if (manageTabAlert) tabAlert.update(myTurn);
	});
	onMount(() => {
		if (!manageTabAlert) return;
		const onVisibility = () => tabAlert.update(myTurn);
		document.addEventListener('visibilitychange', onVisibility);
		return () => {
			document.removeEventListener('visibilitychange', onVisibility);
			tabAlert.restore();
		};
	});
	onDestroy(() => {
		if (manageTabAlert) tabAlert.restore();
	});

	// Transient action pills on seat plates (P13.2): brief 2.4s badges cleared on new street/hand.
	const ACTION_BADGE_MS = 2400;
	let actionBadges = $state<Record<number, { id: number; badge: ActionBadge }>>({});
	let actionBadgeSeq: number | null = null;
	let actionBadgeId = 0;
	let actionBadgeTimers: Record<number, ReturnType<typeof setTimeout>> = {};
	function clearAllBadges() {
		for (const timer of Object.values(actionBadgeTimers)) clearTimeout(timer);
		actionBadgeTimers = {};
		actionBadges = {};
	}
	onDestroy(clearAllBadges);
	$effect(() => {
		const log = activeRunout ? runoutLog(connection.log) : connection.log;
		const newest = log.at(-1)?.seq ?? null;
		if (newest === null) {
			if (!activeRunout) actionBadgeSeq = null;
			return;
		}
		if (actionBadgeSeq === null) {
			actionBadgeSeq = newest;
			return;
		}
		if (newest <= actionBadgeSeq) return;
		const fresh = log.filter((event) => event.seq > actionBadgeSeq!);
		actionBadgeSeq = newest;
		untrack(() => {
			for (const event of fresh) {
				if (event.kind === 'hand_started' || event.kind === 'board') {
					clearAllBadges();
					continue;
				}
				const badge = actionBadge(event);
				if (!badge || event.seat === null || event.seat === undefined) continue;
				const seat = event.seat;
				const prev = actionBadgeTimers[seat];
				if (prev) clearTimeout(prev);
				const id = ++actionBadgeId;
				actionBadges = { ...actionBadges, [seat]: { id, badge } };
				actionBadgeTimers[seat] = setTimeout(() => {
					delete actionBadgeTimers[seat];
					if (actionBadges[seat]?.id === id) {
						const rest = { ...actionBadges };
						delete rest[seat];
						actionBadges = rest;
					}
				}, ACTION_BADGE_MS);
			}
		});
	});

	// What a screen reader hears of the table (P6.6, as the app's VoiceOver does): each new
	// event of the hand log, the board's cards and the pots, from two regions only it reads.
	// What was there when the table opened is not read out.
	let turnSpoken = $state<{ id: number; text: string } | null>(null);
	let spoken = $state<{ id: number; text: string }[]>([]);
	let spokenSeq: number | null = null;
	$effect(() => {
		const log = activeRunout ? runoutLog(connection.log) : connection.log;
		const newest = log.at(-1)?.seq ?? null;
		if (newest === null) {
			if (!activeRunout) spokenSeq = null;
			return;
		}
		const last = spokenSeq;
		if (last === null) {
			spokenSeq = newest;
			return;
		}
		if (newest <= last) return;
		spokenSeq = newest;
		const spokenLines = log
			.filter((event) => event.seq > last)
			.map((event) => spokenEvent(event, view))
			.filter((line): line is string => line !== null);
		if (spokenLines.length)
			spoken = [...untrack(() => spoken), { id: newest, text: spokenLines.join('. ') }].slice(-6);
	});

	// The keyboard at the table (P6.6). When the turn comes, the action panel takes the
	// focus if the keyboard was last in the dock, or nowhere (a removed button leaves it on
	// the page's body); when the turn ends, the dock keeps it, so Tab goes on from there.
	// Never with a scroll: nothing moves when the turn comes round.
	let dock = $state<HTMLElement>();
	let keysInDock = false;
	function focusin(event: FocusEvent) {
		keysInDock = Boolean(dock && event.target instanceof Node && dock.contains(event.target));
	}
	const lost = () => !document.activeElement || document.activeElement === document.body;
	function focusPanel() {
		if (!keysInDock && !lost()) return;
		dock?.querySelector<HTMLElement>('.panel')?.focus({ preventScroll: true });
	}
	function focusDock() {
		if (keysInDock && lost()) dock?.focus({ preventScroll: true });
	}

	// Chips that move (P6.5): a street's bets slide into the pot, and a settled pot goes
	// to each winner. They are drawn over the table and gone when they land; at the
	// speed “Off”, or with reduced motion, there are none.
	type Ghost = { id: number; kind: 'collect' | 'award'; at: string; chip: string };
	let ghosts = $state<Ghost[]>([]);
	let ghostId = 0;
	let lastBets: number[] = [];
	let lastHand: number | null = null;
	let lastSettled = false;
	$effect(() => {
		const handNo = hand?.hand_no ?? null;
		const bets = view.seats.map((seat) => (result ? 0 : (seat?.bet ?? 0)));
		const settled = result !== null;
		const moving = preferences.motion > 0;
		const born: Ghost[] = [];
		if (moving && handNo !== null && handNo === lastHand) {
			lastBets.forEach((was, seat) => {
				if (was > 0 && bets[seat] === 0)
					born.push({
						id: ++ghostId,
						kind: 'collect',
						at: betClass(seat, mine, count),
						chip: chipFor(was, view.settings.big_blind)
					});
			});
			if (settled && !lastSettled && result)
				result.winnings.forEach((won, seat) => {
					if (won > 0)
						born.push({
							id: ++ghostId,
							kind: 'award',
							at: placeClass(seat, mine, count),
							chip: chipFor(won, view.settings.big_blind)
						});
				});
		}
		if (handNo !== lastHand) ghosts = [];
		if (born.length) ghosts = [...untrack(() => ghosts), ...born].slice(-24);
		lastBets = bets;
		lastHand = handNo;
		lastSettled = settled;
	});
	function landed(id: number) {
		ghosts = ghosts.filter((ghost) => ghost.id !== id);
	}

	// At a practice table the guest can change opponents between hands (P5.7a):
	// RiverMind Easy, or a trained bot the server offers for two seats. Also tracks
	// whether `lifelike` is offered for replay setup from in-table hand review.
	let opponents = $state<BotOption[]>([]);
	let allBots = $state<BotOption[]>([]);
	const lifelikeAvailable = $derived(opponents.some((b) => b.kind === 'lifelike'));
	const hostBots = $derived(botsFor(allBots, count));
	onMount(() => {
		fetchConfig()
			.then((config) => {
				allBots = config.bots;
				opponents = config.bots.filter(
					(b) => b.kind === 'heuristic' || (b.champion && (!b.seats || b.seats.includes(2)))
				);
			})
			.catch(() => {
				// The table plays on without the choice.
			});
	});
	const opponent = $derived(view.seats.find((seat) => seat?.kind === 'bot')?.bot ?? null);
	let choosing = $state(false);
	/** The kind asked for that has not sat down yet. */
	let asked = $state<string | null>(null);
	const arriving = $derived(
		asked !== null && asked !== opponent ? opponents.find((b) => b.kind === asked) : undefined
	);
	let opponentError = $state('');
	async function playAgainst(kind: string) {
		opponentError = '';
		choosing = false;
		try {
			asked = await connection.practice(kind);
		} catch (e) {
			asked = null;
			opponentError = `Could not change the opponent: ${e instanceof Error ? e.message : String(e)}`;
		}
	}

	// Reviewing a finished hand without leaving the table (P6.1). The replay takes
	// the hand log's place beside the table, or sits above the table on an upright
	// screen, so the felt, the clocks and the action panel stay where they are
	// and the next hand can be played with a review open. The settled result
	// offers “Review hand” in the dock, and the hand log “Review last hand”: the
	// seat tools have no room for it on a phone without pushing the table down.
	let review = $state<HandDetail | null>(null);
	let reviewLoading = $state(false);
	let reviewPanel = $state<HTMLElement>();
	let reviewHead = $state<HTMLElement>();
	let reviewButton = $state<HTMLButtonElement>();
	/** Whether the viewer was dealt into the hand on the felt, so it is among their hands. */
	const dealtIn = $derived(dealtInAt(view));
	/** A hand has finished at this table, so there may be one of the viewer's to review. */
	const reviewable = $derived(reviewableAt(view));
	const reviewClock = $derived(review && myTurn && view.turn ? clockLeft(view.turn, now) : null);

	/** Open hand `handNo` of this table, or the viewer's newest hand here. */
	async function openReview(handNo: number | null) {
		if (reviewLoading) return;
		reviewLoading = true;
		try {
			const handId = await findHand(view.table_id, handNo);
			if (handId === null) {
				connection.notify(noHandText(handNo));
				return;
			}
			review = await fetchHand(handId);
			await tick();
			// Give the replay the keyboard, and scroll only as far as its heading: on a
			// wide screen that is no scrolling at all, so the action panel stays in view.
			reviewPanel?.focus({ preventScroll: true });
			reviewHead?.scrollIntoView({ block: 'nearest' });
		} catch (e) {
			connection.notify(`Could not open the hand: ${e instanceof Error ? e.message : String(e)}`);
		} finally {
			reviewLoading = false;
		}
	}

	// The hand log's “Review last hand” comes back with the log, so it takes the keyboard once drawn.
	async function closeReview() {
		review = null;
		await tick();
		reviewButton?.focus({ preventScroll: true });
	}

	let rebuyAmount = $state(0);
	const rebuyRoom = $derived(rebuyRoomAt(view));
	const maxRebuy = $derived(Math.max(0, Math.min(rebuyRoom, connection.balance ?? rebuyRoom)));
	$effect.pre(() => {
		if (rebuyAmount <= 0 || rebuyAmount > maxRebuy) rebuyAmount = maxRebuy;
	});
	$effect.pre(() => {
		if (leaveConfirm !== null && !me) leaveConfirm = null;
	});
	$effect.pre(() => {
		if (hostOpen && !isPrivateHost) {
			hostOpen = false;
			kickConfirmSeat = null;
		}
	});
	const busted = $derived(bustedAt(view));

	// Cash-table auto-top-up drawer state (P13.3): persists from server `view.you.auto_rebuy`.
	let autoRebuyOpen = $state(false);
	let autoRebuyMode = $state<AutoRebuyMode>('off');
	let autoRebuyTarget = $state(0);
	let autoRebuyThreshold = $state(0);
	const autoRebuyTag = $derived(autoRebuyBadge(view.you.auto_rebuy, fmt));
	let syncedAutoRebuyKey = '';
	$effect.pre(() => {
		const cfg = view.you.auto_rebuy;
		const key = `${view.table_id}:${cfg?.mode ?? 'off'}:${cfg?.target ?? ''}:${cfg?.threshold ?? ''}:${view.settings.max_buy_in}:${view.settings.min_buy_in}`;
		if (key === syncedAutoRebuyKey) return;
		syncedAutoRebuyKey = key;
		autoRebuyMode = cfg?.mode ?? 'off';
		autoRebuyTarget = cfg?.target ?? view.settings.max_buy_in;
		autoRebuyThreshold = cfg?.threshold ?? view.settings.min_buy_in;
	});
	function toggleAutoRebuy() {
		autoRebuyOpen = !autoRebuyOpen;
		if (autoRebuyOpen) {
			const cfg = view.you.auto_rebuy;
			autoRebuyMode = cfg?.mode ?? 'off';
			autoRebuyTarget = cfg?.target ?? view.settings.max_buy_in;
			autoRebuyThreshold = cfg?.threshold ?? view.settings.min_buy_in;
		}
	}
	function saveAutoRebuy(event: SubmitEvent) {
		event.preventDefault();
		const maxStack = view.settings.max_buy_in;
		const clampedTarget = Math.max(1, Math.min(maxStack, Math.floor(autoRebuyTarget || maxStack)));
		const clampedThreshold = Math.max(
			1,
			Math.min(clampedTarget, Math.floor(autoRebuyThreshold || view.settings.min_buy_in))
		);
		const sent = connection.setAutoRebuy(
			autoRebuyMode === 'off'
				? { mode: 'off' }
				: autoRebuyMode === 'full_stack'
					? { mode: 'full_stack', target: clampedTarget }
					: { mode: 'below_threshold', target: clampedTarget, threshold: clampedThreshold }
		);
		if (sent) autoRebuyOpen = false;
	}

	// Seating from the table (P4.3, P13.3 rat-holing floor): a spectator can hold an empty
	// seat, take any seat, or wait in line; a held seat waits for its player to buy in.
	const hold = $derived(view.you.hold);
	const room = $derived(hasSeatRoom(view));
	const holdLeft = $derived(hold?.until ? Math.max(0, Math.ceil(hold.until - now)) : null);
	const effectiveMin = $derived(effectiveMinBuyInAt(view));
	const ratHoled = $derived(isRatHoledAt(view));
	const ratHoleText = $derived(ratHoleNotice(view, fmt));
	const most = $derived(Math.min(view.settings.max_buy_in, connection.balance ?? Infinity));
	let buyIn = $state(0);
	$effect.pre(() => {
		const low = effectiveMin;
		if (buyIn < low || buyIn > view.settings.max_buy_in) buyIn = Math.max(low, most);
	});
	const short = $derived(connection.balance !== null && connection.balance < effectiveMin);
	let seating = $state(false);

	async function seatTask(task: () => Promise<unknown>) {
		seating = true;
		try {
			await task();
		} catch (e) {
			connection.notify(e instanceof Error ? e.message : String(e));
		} finally {
			seating = false;
		}
	}

	// Safety (P4.5), private player notes & color tags, and in-table social shortcuts (P14.2).
	let syncedNotesMode: boolean | null = null;
	$effect(() => {
		const signed = connection.signedIn;
		if (syncedNotesMode === signed) return;
		syncedNotesMode = signed;
		void playerNotes.sync(signed).catch(() => null);
	});
	$effect(() => {
		for (const seat of view.seats) {
			if (seat && seat.kind === 'human' && seat.ref) {
				playerNotes.rememberName(seat.ref, seat.name);
			}
		}
	});
	const liveSeatRefs = $derived.by(() => {
		const refs: Record<number, string> = {};
		for (const seat of view.seats) {
			if (seat && seat.kind === 'human' && seat.ref) refs[seat.seat] = seat.ref;
		}
		return refs;
	});

	let picked = $state<number | null>(null);
	const pickedInfo = $derived(picked === null ? null : view.seats[picked]);
	const pickedRelation = $derived(connection.relationOf(pickedInfo?.ref ?? null));
	const pickedSavedNote = $derived(playerNotes.get(pickedInfo?.ref ?? null));
	const pickedNamed = $derived(isNamedAccount(pickedInfo?.name));
	let reason = $state<ReportReason>('abuse');
	let reported = $state<string | null>(null);
	let menuNotice = $state<string | null>(null);
	let menuError = $state<string | null>(null);
	let draftTag = $state<PlayerNoteTag | null>(null);
	let draftNote = $state('');
	let noteSaving = $state(false);
	let friendState = $state<Record<string, 'sent' | 'friends'>>({});
	let busy = $state(false);
	let reacting = $state(false);
	const draftChars = $derived(noteCharCount(draftNote));
	const menuStatus = $derived(reported ?? menuNotice);
	$effect.pre(() => {
		// The menu closes when its player leaves the seat.
		if (picked !== null && (!pickedInfo || pickedInfo.kind !== 'human')) picked = null;
	});

	/** The seat whose name opened the player menu. */
	let playerOpener: HTMLElement | null = null;
	function pick(seat: number) {
		reported = null;
		menuNotice = null;
		menuError = null;
		const next = picked === seat ? null : seat;
		closePopovers();
		picked = next;
		if (picked !== null) {
			const target = view.seats[picked];
			const existing = playerNotes.get(target?.ref ?? null);
			draftTag = existing?.tag ?? null;
			draftNote = existing?.note ?? '';
			playerOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
			giveKeys('.player-menu');
		}
	}
	function closePlayer() {
		picked = null;
		playerOpener?.focus({ preventScroll: true });
	}

	async function safetyTask(task: () => Promise<void>) {
		busy = true;
		try {
			await task();
		} catch (e) {
			connection.notify(e instanceof Error ? e.message : String(e));
		} finally {
			busy = false;
		}
	}

	function toggle(kind: RelationKind) {
		const seat = picked;
		const ref = pickedInfo?.ref;
		if (seat === null || !ref) return;
		void safetyTask(() =>
			pickedRelation === kind ? connection.unrelate(ref) : connection.relate(seat, kind)
		);
	}

	function sendReport() {
		const seat = picked;
		if (seat === null) return;
		menuNotice = null;
		menuError = null;
		void safetyTask(async () => {
			const recorded = await connection.report(seat, reason);
			reported = recorded
				? 'Thanks: the report was sent for review.'
				: 'You already reported this today; it counts once.';
		});
	}

	async function persistNote(tag: PlayerNoteTag | null, noteText: string) {
		const info = pickedInfo;
		if (!info?.ref || noteSaving) return;
		if (noteCharCount(noteText) > MAX_NOTE_LENGTH) {
			menuError = `Note must be at most ${MAX_NOTE_LENGTH} characters.`;
			return;
		}
		noteSaving = true;
		reported = null;
		menuError = null;
		try {
			const saved = await playerNotes.save(info.ref, tag, noteText, info.name);
			draftTag = saved?.tag ?? null;
			draftNote = saved?.note ?? '';
			menuNotice = saved ? 'Private note saved.' : 'Private note cleared.';
		} catch (e) {
			menuError = e instanceof Error ? e.message : String(e);
		} finally {
			noteSaving = false;
		}
	}

	function toggleNoteTag(tag: PlayerNoteTag) {
		const next = draftTag === tag ? null : tag;
		draftTag = next;
		void persistNote(next, draftNote);
	}

	async function clearPickedNote() {
		const info = pickedInfo;
		if (!info?.ref || noteSaving) return;
		noteSaving = true;
		reported = null;
		menuError = null;
		try {
			await playerNotes.remove(info.ref);
			draftTag = null;
			draftNote = '';
			menuNotice = 'Private note cleared.';
		} catch (e) {
			menuError = e instanceof Error ? e.message : String(e);
		} finally {
			noteSaving = false;
		}
	}

	async function addPickedFriend() {
		const info = pickedInfo;
		if (!info?.ref || busy) return;
		busy = true;
		reported = null;
		menuNotice = null;
		menuError = null;
		try {
			const res = await askFriendByRef(info.ref);
			const link = res.friends.find((f) => f.ref === info.ref);
			const nowFriends = link?.status === 'friends';
			friendState = { ...friendState, [info.ref]: nowFriends ? 'friends' : 'sent' };
			menuNotice = nowFriends
				? `You and ${info.name} are now friends.`
				: `Friend request sent to ${info.name}.`;
		} catch (e) {
			menuError = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	const note = 'note text-green-light text-shadow-ink';
	// A menu that opens from the bar lies over the table at every size, so opening one
	// never moves the table or the seats under the pointer.
	const popover =
		'absolute top-[calc(100%+4px)] left-0 z-7 p-4 [box-shadow:0_0_0_1px_var(--edge),var(--elevation-3)] phone:inset-x-0 phone:w-auto side:left-auto side:w-[min(460px,calc(100vw_-_32px))]';
	const bet =
		'bet absolute z-2 flex -translate-1/2 animate-pop items-center gap-3 rounded-full bg-[rgb(12_13_21/0.94)] py-1 pr-4 pl-2 text-s whitespace-nowrap text-paper phone:gap-[3px] phone:py-0 phone:pr-2 phone:pl-1 phone:text-xs';
	// A seat nobody is in: a dashed outline on the felt, and a button when the viewer may take it.
	const emptySeat =
		'empty absolute -translate-1/2 border-2 border-dashed bg-[rgb(12_13_21/0.35)] px-5 py-2 text-s rounded-[10px] phone:px-3 phone:py-1';
	const empty = `${emptySeat} phone:text-xs`;
	const openSeat = `${emptySeat} open z-3 cursor-pointer border-gold text-gold-light enabled:hover:bg-[rgb(12_13_21/0.7)] enabled:hover:outline-2 enabled:hover:outline-gold-light focus-visible:bg-[rgb(12_13_21/0.7)] focus-visible:outline-2 focus-visible:outline-gold-light disabled:cursor-default disabled:opacity-60`;

	let copied = $state(false);
	const inviteLink = $derived(view.invite ? inviteLinkFor(location.origin, view.invite) : null);
	// A private table the guest just made opens with its link to copy (P6.7a), once: they
	// made it to share. It does not take the keyboard, as voice's card does not.
	$effect(() => {
		if (inviteLink && connection.madePrivate === view.table_id) {
			connection.madePrivate = null;
			closePopovers();
			sharing = true;
		}
	});
	async function copyInvite() {
		if (!inviteLink) return;
		try {
			await navigator.clipboard.writeText(inviteLink);
			copied = true;
			setTimeout(() => (copied = false), 2000);
		} catch {
			// The field shows the link to copy by hand.
		}
	}
</script>

<svelte:window
	onkeydown={keydown}
	onkeyup={(e) => {
		if (voiceEnabled) voice.keyup(e);
	}}
	onfocusin={focusin}
/>

<!-- Wide screens: the table on the left; the action dock, the seat tools and the hand log in a
     column on the right, narrower on a laptop (`lap:`). Narrow landscape screens (`tall:`): one
     column, the seat tools above the table so they never move, and the dock pinned to the bottom.

     A phone or a tablet held upright (`phone:`) shows the game on its first screen and the rest
     below it. What stands above the table (`--above`: the bar and, on a tablet, the site header),
     the table and a zone as tall as the action panel (`--zone`) add up to the small viewport, the
     one the browser leaves with its toolbars showing, so nothing is cut off on arriving and the
     table never changes size. The dock is the last row and sticks to the bottom of the screen:
     waiting, it is a strip under the seat tools, which sit at the top of the zone; on the viewer's
     turn the panel rises over the zone and stops at the table's edge. The hand log and the
     play-money note follow below the first screen. A phone alone (`pocket:`) has no site header
     and shortens the bar's labels. -->
<section
	class={[
		'nl-table grid items-start',
		compact
			? 'compact-tile ui-inset grid-cols-1 gap-3 p-3'
			: 'grid-cols-[minmax(0,1fr)_360px] grid-rows-[auto_auto_auto_1fr_auto] gap-x-8 gap-y-6 lap:grid-cols-[minmax(0,1fr)_300px] tall:grid-cols-1 tall:grid-rows-none phone:gap-4 side:grid-cols-[minmax(0,1fr)_256px] side:grid-rows-[auto_minmax(0,1fr)_auto_auto_auto] side:gap-x-4 side:gap-y-0 phone:[--zone:calc(176px_+_env(safe-area-inset-bottom))] pocket:[--zone:calc(172px_+_env(safe-area-inset-bottom))]',
		!compact &&
			(hasSwitcher
				? view.tournament
					? 'phone:[--above:212px] pocket:[--above:calc(max(4px,env(safe-area-inset-top))_+_136px)]'
					: 'phone:[--above:184px] pocket:[--above:calc(max(4px,env(safe-area-inset-top))_+_108px)]'
				: view.tournament
					? 'phone:[--above:160px] pocket:[--above:calc(max(4px,env(safe-area-inset-top))_+_84px)]'
					: 'phone:[--above:132px] pocket:[--above:calc(max(4px,env(safe-area-inset-top))_+_56px)]'),
		compact && focused && 'outline-2 outline-gold',
		compact && !focused && myTurn && 'animate-nudge outline-2 outline-amber'
	]}
	class:my-turn={myTurn}
	data-table-id={view.table_id}
	data-compact={compact ? 'true' : undefined}
	data-focused={focused ? 'true' : undefined}
	aria-label={compact ? `Table ${view.name}` : 'Table'}
	onpointerdown={() => onfocus?.()}
>
	<div class="sr-only" role="log" aria-label="Table events">
		{#each spoken as line (line.id)}<p>{line.text}</p>{/each}
	</div>
	<div class="sr-only" aria-live="assertive">
		{#if turnSpoken}{#key turnSpoken.id}<p>{turnSpoken.text}</p>{/key}{/if}
	</div>
	<div
		class="bar relative z-6 col-span-full row-1 flex min-h-24 flex-wrap items-center gap-6 phone:min-h-20 phone:gap-4 pocket:gap-2 side:col-2 side:min-h-0 side:gap-x-3 side:gap-y-2 side:pt-[max(4px,env(safe-area-inset-top))] side:pb-2"
	>
		{#if me}
			<button
				type="button"
				class="ui-btn small leave phone:px-1"
				aria-expanded={leaveConfirm !== null ? true : undefined}
				aria-controls={leaveConfirm !== null ? 'table-leave' : undefined}
				onclick={requestLeave}
			>
				<span aria-hidden="true">←</span>
				<span>Leave<span class="pocket:sr-only side:sr-only">&#32;table</span></span>
			</button>
		{:else}
			<button
				type="button"
				class="ui-btn small leave phone:px-1"
				onclick={() => connection.leave()}
			>
				<span aria-hidden="true">←</span> Lobby
			</button>
		{/if}
		{#if inviteLink || (me && !view.practice)}
			<!-- A private table's link, and friends to invite (P11.4). At a public table it is
			     friends alone, and a phone's crowded bar leaves it to the friends page. -->
			<button
				type="button"
				class={['ui-btn small invite-open', !inviteLink && 'pocket:hidden side:hidden']}
				aria-expanded={sharing}
				aria-controls="table-share"
				onclick={toggleSharing}
			>
				Invite
			</button>
		{/if}
		{#if isPrivateHost}
			<!-- A phone's bar has no room beside voice's buttons: there the hand log's heading has it. -->
			<button
				type="button"
				class={['ui-btn small host-open pocket:hidden side:px-2', view.paused && 'amber']}
				aria-expanded={hostOpen}
				aria-controls="table-host"
				onclick={toggleHost}
			>
				Host{#if view.paused}
					· Paused{/if}
			</button>
		{/if}
		{#if view.tournament}
			<button
				type="button"
				class="ui-btn small blue tournament-open side:px-2"
				aria-expanded={tournamentOpen}
				aria-controls="table-tournament"
				onclick={toggleTournament}
			>
				{tournamentTag(view.tournament)}
			</button>
			<!-- Always-visible live tournament HUD (P16.1, P16.2): next-level/break clock,
			     BBA indicator, average stack, viewer rank, bubble/H4H/ITM/break badge & lobby link. -->
			<div
				class="tournament-hud flex max-w-full min-w-0 flex-wrap items-center gap-x-3 gap-y-1 rounded-[6px] border border-deep-slate bg-ink px-3 py-1 text-xs text-paper-shade phone:px-2"
				role="group"
				aria-label="Tournament HUD"
				data-tournament-hud
			>
				{#if hudCountdown}
					<span
						class={[
							'whitespace-nowrap',
							hudCountdown.breakMode ? 'text-blue-light' : 'text-gold-light'
						]}
						data-hud-clock
						aria-live="off"
					>
						{hudCountdown.label}
					</span>
				{/if}
				{#if hudIsBba}
					<span
						class="rounded-[4px] border border-blue-light bg-blue-deep px-2 text-xs whitespace-nowrap text-blue-light"
						data-hud-bba
						title="Big-Blind Ante active"
					>
						BBA
					</span>
				{/if}
				{#if view.tournament.status === 'running' && hudAvgStack > 0}
					<span class="whitespace-nowrap text-mist" data-hud-avg>
						Avg <strong class="text-paper">{fmt(hudAvgStack)}</strong>
					</span>
				{/if}
				{#if view.tournament.status === 'running' && hudRank !== null && hudRemaining > 0}
					<span class="whitespace-nowrap text-gold-light" data-hud-rank>
						{hudRank} / {hudRemaining}
					</span>
				{/if}
				{#if hudBadge}
					<span
						class="rounded-[4px] border px-2 text-xs whitespace-nowrap {HUD_BADGE_TONE[
							hudBadge.kind
						]}"
						data-hud-status={hudBadge.kind}
					>
						{hudBadge.label}
					</span>
				{/if}
				{#if tourneyDetail?.pko}
					<span
						class="rounded-[4px] border border-gold bg-amber-deep px-2 text-xs whitespace-nowrap text-gold-light"
						data-hud-pko
					>
						PKO
					</span>
				{/if}
				<a
					class="whitespace-nowrap text-gold-light underline hover:text-gold"
					href={resolve('/tournaments/[id]', { id: tournamentHrefId })}
					data-hud-lobby
				>
					Lobby
				</a>
			</div>
		{/if}
		<!-- A phone's bar has no room beside voice's buttons: there the hand log's heading has it. -->
		<button
			type="button"
			class="ui-btn small settings-open pocket:hidden side:px-2"
			aria-expanded={settingsOpen}
			aria-controls="table-settings"
			onclick={toggleSettings}
		>
			Settings
		</button>
		{#if voiceEnabled && voice.phase !== 'idle'}
			<NlVoice {voice} />
		{/if}
		{#if onaddtable && !compact}
			<button
				type="button"
				class="ui-btn small add-table-btn px-2 pocket:hidden side:hidden"
				data-add-table
				title="Open another table (up to 4 at once)"
				onclick={onaddtable}
			>
				+ Table
			</button>
		{/if}
		{#if view.practice}
			<span
				class="practice-tag bg-gold px-4 py-1 text-s whitespace-nowrap text-ink rounded-full [box-shadow:var(--elevation-1)]"
				title="Practice chips: your wallet is not touched"
			>
				Practice
			</span>
			{#if view.setup}
				<span
					class="setup-tag tag bg-ink px-3 text-s whitespace-nowrap text-gold-light pocket:hidden side:hidden"
					title={COACH_SETUP_NOTE}
				>
					{view.setup.kind === 'drill' ? 'Drill' : 'Set-up'}
				</span>
			{/if}
			<button
				type="button"
				class={['ui-btn small coach-open pocket:px-2 side:px-2', liveCoach && 'blue']}
				aria-expanded={coachOpen}
				aria-controls="table-coach"
				onclick={toggleCoach}
			>
				Coach{#if liveCoach && coachAdvice?.verdict}<span class="coach-verdict">
						· {RATING_LABELS[coachAdvice.verdict.rating]}
					</span>{/if}
			</button>
		{/if}
		<div
			class="meta flex-1 text-center text-mist capitalize text-shadow-ink phone:text-s pocket:min-w-0 pocket:truncate side:order-last side:basis-[48%] side:truncate side:text-left"
		>
			{#if hand}<span class="pocket:sr-only">Hand&#32;</span>{/if}{handLine(view)}
		</div>
		<div
			class="stakes ml-auto flex items-center gap-3 text-paper-shade text-shadow-ink phone:text-s side:order-last"
			aria-label={view.settings.ante > 0 ? 'Blinds and ante' : 'Blinds'}
		>
			<span class="sprite chip chip-red size-7 pocket:hidden side:hidden" aria-hidden="true"
			></span>{formatBlinds(
				view.settings.small_blind,
				view.settings.big_blind,
				view.settings.ante,
				preferences.displayInBb
			)}{#if hudIsBba && view.settings.ante > 0}&#32;BBA{/if}
		</div>
		<button
			type="button"
			class="ui-btn small choice bb-toggle px-2 side:order-last"
			aria-pressed={preferences.displayInBb}
			aria-label="BB: display amounts in big blinds"
			title={preferences.displayInBb
				? 'Showing big blinds (switch to chips)'
				: 'Showing chips (switch to big blinds)'}
			onclick={() => preferences.set('displayInBb', !preferences.displayInBb)}
		>
			BB
		</button>
		<!-- A phone, upright or sideways, has no site header at a table, so its connection lamp is here. -->
		<span class="lamp hidden pocket:inline-flex side:ml-auto side:inline-flex">
			<ConnectionStatus status={connection.status} />
		</span>
		{#if leaveConfirm !== null}
			<div
				id="table-leave"
				class="leave-confirm ui-inset {popover} grid w-[min(100%,460px)] gap-4 text-mist outline-none"
				role="alertdialog"
				aria-label="Leave table"
				tabindex="-1"
			>
				<p class="text-paper">
					{#if leaveConfirm === 'tournament'}
						Leaving a tournament under way forfeits your seat and entry. Sit out instead if you want
						to step away.
					{:else}
						You have {fmt(
							mine !== null ? seatPotContribution(view, mine) : 0
						)}{preferences.displayInBb ? '' : ' chips'} in the pot. Leaving now folds your hand.
					{/if}
				</p>
				<div class="flex flex-wrap items-center gap-3">
					<button type="button" class="ui-btn small red confirm-leave" onclick={confirmLeave}>
						{leaveConfirm === 'tournament' ? 'Forfeit and leave' : 'Leave anyway'}
					</button>
					<button type="button" class="ui-btn small" onclick={closeLeave}>Stay</button>
				</div>
			</div>
		{/if}
		{#if sharing && (inviteLink || me)}
			<div
				id="table-share"
				class="share ui-inset {popover} flex w-[min(100%,560px)] flex-wrap items-center gap-4 outline-none"
				role="group"
				aria-label={inviteLink ? 'Invite link' : 'Invite friends'}
				tabindex="-1"
			>
				{#if inviteLink}
					<label class="min-w-0 flex-[1_1_260px]">
						<span class="sr-only">Invite link</span>
						<input
							class="ui-field w-full"
							type="text"
							readonly
							value={inviteLink}
							onfocus={(e) => e.currentTarget.select()}
						/>
					</label>
					<button type="button" class="ui-btn small amber" onclick={copyInvite}>
						{copied ? 'Copied' : 'Copy'}
					</button>
					<span class={note}>This private table is not listed: anyone with the link can join.</span>
				{/if}
				{#if me && !view.practice}<FriendInviteList tableId={view.table_id} />{/if}
			</div>
		{/if}
		{#if isPrivateHost && hostOpen}
			<div
				id="table-host"
				class="table-host ui-inset {popover} grid max-h-[min(640px,calc(100svh_-_120px))] w-[min(100%,520px)] gap-4 overflow-y-auto text-mist outline-none pocket:fixed pocket:top-[calc(max(4px,env(safe-area-inset-top))_+_48px)] pocket:max-h-[calc(100svh_-_64px)]"
				role="dialog"
				aria-label="Host controls"
				tabindex="-1"
			>
				<div class="flex items-center justify-between gap-4">
					<h2 class="text-m text-gold text-shadow-ink">Host controls</h2>
					<button type="button" class="ui-btn small" onclick={closeHost}>Close</button>
				</div>
				<div
					class="flex flex-wrap items-center justify-between gap-3 rounded-[6px] border border-deep-slate bg-ink px-4 py-3"
				>
					<div class="grid gap-1">
						<span class="text-s text-paper">
							{view.paused ? 'Dealing is paused between hands.' : 'Dealing is active.'}
						</span>
						<span class="text-xs text-mist">
							Pausing takes effect as soon as any hand under way finishes.
						</span>
					</div>
					<button
						type="button"
						class={['ui-btn small', view.paused ? 'green' : 'amber']}
						disabled={!connection.connected}
						onclick={() => connection.hostPause(!view.paused)}
					>
						{view.paused ? 'Resume dealing' : 'Pause dealing'}
					</button>
				</div>
				<div class="grid gap-2">
					<h3 class="text-s text-gold-light">Seats &amp; bots</h3>
					<ul class="grid gap-2" aria-label="Table seats">
						{#each seatRows as row (row.seat)}
							<li
								class="flex flex-wrap items-center justify-between gap-2 rounded-[6px] border border-deep-slate bg-ink px-3 py-2 text-s"
								data-host-seat={row.seat}
							>
								<span class="min-w-0 truncate text-paper">
									Seat {row.seat + 1}: {row.info ? row.info.name : 'Empty'}{#if row.info?.host}<span
											class="ml-2 rounded-[4px] border border-gold bg-amber-deep px-2 text-xs text-gold-light"
										>
											Host
										</span>{/if}
								</span>
								{#if row.info && row.info.kind === 'human'}
									{#if row.seat !== mine}
										{#if kickConfirmSeat === row.seat}
											<div class="flex flex-wrap items-center gap-2">
												<span class="text-xs text-red-light">Kick {row.info.name}?</span>
												<button
													type="button"
													class="ui-btn small red"
													disabled={!connection.connected}
													onclick={() => {
														connection.hostKick(row.seat);
														kickConfirmSeat = null;
													}}
												>
													Confirm kick
												</button>
												<button
													type="button"
													class="ui-btn small"
													onclick={() => (kickConfirmSeat = null)}
												>
													Cancel
												</button>
											</div>
										{:else}
											<button
												type="button"
												class="ui-btn small red"
												disabled={!connection.connected}
												onclick={() => (kickConfirmSeat = row.seat)}
											>
												Kick
											</button>
										{/if}
									{/if}
								{:else}
									<div class="flex flex-wrap items-center gap-2">
										<select
											class="ui-field min-w-0 text-s"
											aria-label="Seat {row.seat + 1} bot"
											value={row.info?.bot ?? ''}
											disabled={!connection.connected}
											onchange={(e) => connection.hostBot(row.seat, e.currentTarget.value || null)}
										>
											<option value="">Empty</option>
											{#each hostBots as bot (bot.kind)}
												<option value={bot.kind}>{bot.label}</option>
											{/each}
										</select>
										{#if row.info?.kind === 'bot'}
											<button
												type="button"
												class="ui-btn small"
												disabled={!connection.connected}
												onclick={() => connection.hostBot(row.seat, null)}
											>
												Remove
											</button>
										{/if}
									</div>
								{/if}
							</li>
						{/each}
					</ul>
				</div>
				{#if view.settings.allow_run_it_twice || view.settings.allow_rabbit_hunt}
					<p class="border-t border-deep-slate pt-2 text-xs text-haze">
						House rules active: {[
							view.settings.allow_run_it_twice ? 'Run It Twice' : null,
							view.settings.allow_rabbit_hunt ? 'Rabbit Hunting' : null
						]
							.filter(Boolean)
							.join(' · ')} (excluded from public leaderboards).
					</p>
				{/if}
			</div>
		{/if}
		{#if settingsOpen}
			<div
				id="table-settings"
				class="table-settings ui-inset {popover} grid outline-none max-h-[min(640px,calc(100svh_-_120px))] w-[min(100%,560px)] gap-4 overflow-y-auto pocket:fixed pocket:top-[calc(max(4px,env(safe-area-inset-top))_+_48px)] pocket:max-h-[calc(100svh_-_64px)]"
				role="dialog"
				aria-label="Settings"
				tabindex="-1"
			>
				<div class="flex items-center justify-between gap-4">
					<h2 class="text-m text-gold text-shadow-ink">Settings</h2>
					<button type="button" class="ui-btn small" onclick={closeSettings}>Close</button>
				</div>
				<SettingsPanel {voice} />
			</div>
		{/if}
		{#if view.tournament && tournamentOpen}
			<div
				id="table-tournament"
				class="table-tournament ui-inset {popover} grid outline-none max-h-[min(640px,calc(100svh_-_120px))] w-[min(100%,560px)] gap-3 overflow-y-auto pocket:fixed pocket:top-[calc(max(4px,env(safe-area-inset-top))_+_48px)] pocket:max-h-[calc(100svh_-_64px)]"
				role="dialog"
				aria-label="Tournament"
				tabindex="-1"
			>
				<TournamentPanel
					info={view.tournament}
					tableId={view.table_id}
					tournamentId={tournamentHrefId}
					detail={tourneyDetail}
					serverTime={view.server_time}
					seated={me !== null}
					onclose={closeTournament}
					onleft={() => void connection.refreshBalance()}
					onwatch={(targetTableId) => {
						closeTournament();
						connection.watch(targetTableId);
					}}
					onrefresh={() => {
						void connection.refreshBalance();
						void refreshTourneyDetail(true);
					}}
				/>
			</div>
		{/if}
		{#if view.practice && coachOpen}
			<div
				id="table-coach"
				class="table-coach ui-inset {popover} grid outline-none max-h-[min(640px,calc(100svh_-_120px))] w-[min(100%,560px)] gap-4 overflow-y-auto pocket:fixed pocket:top-[calc(max(4px,env(safe-area-inset-top))_+_48px)] pocket:max-h-[calc(100svh_-_64px)]"
				role="dialog"
				aria-label={COACH_TITLE}
				tabindex="-1"
			>
				<div class="flex items-center justify-between gap-4">
					<h2 class="text-m text-gold text-shadow-ink">{COACH_TITLE}</h2>
					<button type="button" class="ui-btn small" onclick={closeCoach}>Close</button>
				</div>
				{#if view.setup}
					<p class="text-s text-gold-light">{view.setup.label} · {COACH_SETUP_NOTE}</p>
				{/if}
				<div class="flex flex-wrap items-center gap-3">
					<label class="flex cursor-pointer items-center gap-2 text-s text-paper">
						<input type="checkbox" class="size-8 accent-gold" bind:checked={liveCoach} />
						Auto-feedback after each action
					</label>
					<button
						type="button"
						class="ui-btn small blue"
						disabled={!myTurn || coachLoading}
						onclick={() => requestPracticeCoach(null)}
					>
						{coachLoading ? 'Checking…' : 'Hint'}
					</button>
					{#if view.setup}
						<button type="button" class="ui-btn small amber" onclick={repeatSetupSpot}>
							{view.setup.kind === 'drill' ? 'Next drill' : 'Repeat spot'}
						</button>
					{/if}
				</div>
				{#if coachError}
					<p class="text-s text-red-light" role="alert">{coachError}</p>
				{/if}
				{#if coachAdvice}
					<CoachCard advice={coachAdvice} compact />
				{:else}
					<p class="text-s text-mist">
						Tap <strong>Hint</strong> on your turn, or enable auto-feedback to see basic-strategy principles
						and what RiverMind Hard plays after each decision.
					</p>
				{/if}
				<div
					class="flex flex-wrap items-center justify-between gap-2 border-t-2 border-deep-slate pt-3 text-s text-paper-shade"
				>
					<span role="status">{coachStatsLine(coachStats)}</span>
					{#if coachStats.total > 0}
						<button
							type="button"
							class="ui-btn small"
							onclick={() => (coachStats = EMPTY_COACH_STATS)}
						>
							Reset
						</button>
					{/if}
				</div>
				<div class="grid gap-2 border-t-2 border-deep-slate pt-3">
					<h3 class="text-s text-gold-light">Focused drills ({ALL_DRILLS.length})</h3>
					<div class="flex flex-wrap gap-2">
						{#each ALL_DRILLS as item (item.id)}
							{@const prog = drillProgressById[item.id]}
							{@const badge = prog ? masteryStatus(prog) : null}
							<button
								type="button"
								class={['ui-btn small', view.setup?.drill === item.id && 'amber']}
								data-drill={item.id}
								onclick={() => startDrillFromTable(item.id)}
							>
								<span>{item.shortTitle}</span>
								{#if prog && prog.attempts > 0 && badge}
									<span class="ml-1 text-xs text-paper-shade">
										· {Math.round(prog.mastery_score)}%
									</span>
								{/if}
							</button>
						{/each}
					</div>
				</div>
			</div>
		{/if}
		{#if picked !== null && pickedInfo}
			<div
				class="player-menu ui-inset {popover} grid max-h-[min(640px,calc(100svh_-_120px))] w-[min(100%,460px)] gap-4 overflow-y-auto text-mist outline-none"
				role="dialog"
				aria-label="Player {pickedInfo.name}"
				tabindex="-1"
			>
				<div class="flex flex-wrap items-center justify-between gap-3">
					<p class="who-menu flex min-w-0 items-center gap-2">
						{#if draftTag}
							<span
								class={[
									'inline-block size-4 shrink-0 rounded-full',
									NOTE_TAG_META[draftTag].dotClass
								]}
								aria-hidden="true"
							></span>
						{/if}
						<strong class="truncate text-gold-light">
							{pickedInfo.name}
						</strong>{#if pickedRelation}<span class={note}>
								{` · ${relationText(pickedRelation)}`}
							</span>{/if}
					</p>
					<button type="button" class="ui-btn small" onclick={closePlayer}>Close</button>
				</div>
				{#if pickedNamed && pickedInfo.ref}
					{@const fStatus = friendState[pickedInfo.ref] ?? null}
					<div class="menu-row social-row flex flex-wrap items-center gap-3">
						<a
							class="ui-btn small view-profile"
							href="{resolve('/player')}?name={encodeURIComponent(pickedInfo.name)}"
							target="_blank"
							rel="noopener"
						>
							View profile
						</a>
						<button
							type="button"
							class="ui-btn small green add-friend"
							disabled={busy || fStatus !== null}
							onclick={addPickedFriend}
						>
							{fStatus === 'friends'
								? 'Friends'
								: fStatus === 'sent'
									? 'Request sent'
									: 'Add friend'}
						</button>
					</div>
				{/if}
				{#if pickedInfo.ref}
					<div class="player-notes grid gap-3 border-t-2 border-deep-slate pt-3">
						<div class="flex items-baseline justify-between gap-2">
							<span class="text-s text-gold-light">Private tag &amp; note</span>
							<span class="text-xs text-haze">{draftChars}/{MAX_NOTE_LENGTH}</span>
						</div>
						<div
							class="note-tags flex flex-wrap gap-2"
							role="group"
							aria-label="Color tag for {pickedInfo.name}"
						>
							{#each PLAYER_NOTE_TAGS as tagId (tagId)}
								{@const meta = NOTE_TAG_META[tagId]}
								{@const active = draftTag === tagId}
								<button
									type="button"
									class={[
										'ui-btn small flex items-center gap-2 px-3',
										active ? 'outline-2 outline-gold text-paper' : 'text-mist'
									]}
									data-note-tag-option={tagId}
									aria-pressed={active}
									title={meta.description}
									disabled={noteSaving}
									onclick={() => toggleNoteTag(tagId)}
								>
									<span
										class={['inline-block size-3 shrink-0 rounded-full', meta.dotClass]}
										aria-hidden="true"
									></span>
									<span>{meta.label}</span>
								</button>
							{/each}
						</div>
						<form
							class="grid gap-2"
							onsubmit={(e) => {
								e.preventDefault();
								void persistNote(draftTag, draftNote);
							}}
						>
							<label class="grid gap-1">
								<span class="sr-only">Private note for {pickedInfo.name}</span>
								<textarea
									class="ui-field min-h-[60px] w-full resize-y py-2"
									rows="2"
									maxlength={MAX_NOTE_LENGTH}
									placeholder="Private note (only you see this)"
									bind:value={draftNote}></textarea>
							</label>
							<div class="flex flex-wrap items-center gap-3">
								<button type="submit" class="ui-btn small amber" disabled={noteSaving}>
									{noteSaving ? 'Saving…' : 'Save note'}
								</button>
								{#if pickedSavedNote || draftTag !== null || draftNote.trim() !== ''}
									<button
										type="button"
										class="ui-btn small"
										disabled={noteSaving}
										onclick={clearPickedNote}
									>
										Clear note
									</button>
								{/if}
								<span class="text-xs text-haze">
									Private to you — never visible to {pickedInfo.name}.
								</span>
							</div>
						</form>
					</div>
				{/if}
				<div class="menu-row flex flex-wrap items-center gap-4 border-t-2 border-deep-slate pt-3">
					<button
						type="button"
						class="ui-btn small"
						aria-pressed={pickedRelation === 'mute'}
						disabled={busy}
						onclick={() => toggle('mute')}
					>
						{pickedRelation === 'mute' ? 'Unmute' : 'Mute'}
					</button>
					<button
						type="button"
						class="ui-btn small red"
						aria-pressed={pickedRelation === 'block'}
						disabled={busy}
						onclick={() => toggle('block')}
					>
						{pickedRelation === 'block' ? 'Unblock' : 'Block'}
					</button>
				</div>
				<p class="hint text-s text-paper-shade">
					Muting hides their reactions. Blocking also keeps quick seat from seating you together.
				</p>
				{#if voice.inVoice && pickedInfo.ref}
					{@const ref = pickedInfo.ref}
					<div
						class="menu-row voice-row flex flex-wrap items-center gap-4"
						role="group"
						aria-label="Voice"
					>
						<button
							type="button"
							class={['ui-btn small', voice.isMuted(ref) && 'red']}
							aria-pressed={voice.isMuted(ref)}
							onclick={() => voice.toggleMute(ref)}
						>
							Mute voice
						</button>
						<label class="flex items-center gap-3 text-s">
							Volume
							<input
								type="range"
								class="ui-range w-80"
								min="0"
								max="200"
								step="5"
								value={Math.round(voice.volumeOf(ref) * 100)}
								aria-valuetext="{Math.round(voice.volumeOf(ref) * 100)}%"
								oninput={(e) => voice.setVolume(ref, Number(e.currentTarget.value) / 100)}
							/>
							<span class="w-20 text-right">{Math.round(voice.volumeOf(ref) * 100)}%</span>
						</label>
					</div>
				{/if}
				<form
					class="menu-row flex flex-wrap items-center gap-4"
					onsubmit={(e) => {
						e.preventDefault();
						sendReport();
					}}
				>
					<label>
						<span class="sr-only">Reason</span>
						<select class="ui-field" bind:value={reason}>
							{#each REPORT_REASONS as option (option.reason)}
								<option value={option.reason}>{option.text}</option>
							{/each}
						</select>
					</label>
					<button type="submit" class="ui-btn small amber" disabled={busy}>Report</button>
				</form>
				{#if reason === 'voice'}<p class="hint text-s text-paper-shade" data-report="voice">
						{VOICE_REPORT_NOTE}
					</p>{/if}
				{#if menuError}<p class="text-s text-red-light" role="alert">{menuError}</p>{/if}
				{#if menuStatus}<p class={note} role="status">{menuStatus}</p>{/if}
			</div>
		{/if}
	</div>

	<!-- The arena leaves room around the felt for the seats on its rail. On a phone or an upright
	     tablet it is what the first screen has left, and never shorter than nine pods and the board
	     need; its foot holds the viewer's seat, which hangs below the felt. -->
	<div
		class={[
			'arena seats-' + count,
			compact
				? 'px-16 pt-14 pb-24'
				: 'col-1 row-[2/5] px-37 pt-32 pb-54 lap:px-33 lap:pt-30 lap:pb-48 phone:h-[calc(100svh_-_var(--above)_-_var(--zone))] phone:max-h-[calc((100vw_-_8px)_*_1.45_+_68px)] phone:min-h-[424px] phone:px-0 phone:pt-0 phone:pb-34 tab:pb-46 side:row-[1/4] side:h-svh side:max-h-none side:min-h-[300px] side:px-24 side:pt-[max(44px,env(safe-area-inset-top))] side:pb-[calc(56px_+_env(safe-area-inset-bottom))]',
			!compact && (review ? 'tall:row-4 phone:row-3' : 'tall:row-3 phone:row-2')
		]}
	>
		<div
			class={[
				'stage relative mx-auto',
				compact
					? 'aspect-[18/10] w-full min-h-[220px] min-w-0 [--board-above:44px] [--board-below:46px] [--seat-clear:calc(var(--seat-w)/2_+_28px)] [--seat-drop:54px] [--seat-w:122px] [--tag-level:40px] [--tag-side:58px]'
					: 'aspect-[21/10] w-[min(100%,calc((100dvh-340px)*2.1))] min-h-[min(420px,calc(100dvh-350px))] min-w-[min(100%,560px)] [--seat-clear:calc(var(--seat-w)/2_+_50px)] [--board-above:82px] [--board-below:86px] [--seat-drop:88px] [--tag-level:64px] [--tag-side:92px] [--seat-w:clamp(176px,13.2vw,190px)] lap:aspect-[18/10] lap:[--board-above:63px] lap:[--board-below:67px] lap:[--seat-w:150px] lap:min-h-[min(400px,calc(100dvh-330px))] lap:w-[min(100%,calc((100dvh-330px)*1.8))] lap:min-w-[min(100%,480px)] tall:aspect-[16/10] tall:min-h-0 tall:w-[min(100%,calc((100dvh-520px)*1.6))] tall:min-w-[min(100%,520px)] phone:aspect-auto phone:h-full phone:w-full phone:min-w-0 phone:[--pod-drop:60px] phone:[--pod-lift:-34px] tab:[--pod-drop:78px] tab:[--pod-lift:-44px] side:[--board-above:50px] side:[--board-below:52px] side:[--seat-clear:calc(var(--seat-w)/2_+_34px)] side:[--seat-drop:58px] side:[--seat-w:84px] side:[--tag-level:50px] side:[--tag-side:66px]'
			]}
		>
			<div class="felt ui-table absolute inset-0 lap:[--table-unit:2px]" aria-hidden="true"></div>
			<div
				class={[
					'centre absolute left-1/2 z-1 grid -translate-1/2 justify-items-center text-center',
					compact
						? 'top-[48%] gap-2 [--k:0.75]'
						: secondBoard
							? 'top-[48%] gap-1.5 [--k:1] lap:[--k:0.8] phone:top-1/2 phone:gap-1 phone:[--k:0.85] tab:[--k:1] pocket:top-[51.5%] side:top-[48%] side:gap-1 side:[--k:0.55]'
							: 'top-[48%] gap-4 [--k:1.4] lap:[--k:1] phone:top-1/2 phone:gap-3 tab:[--k:1.4] pocket:top-[51.5%] side:top-[48%] side:gap-1 side:[--k:0.7]'
				]}
			>
				<div class="pot-line flex min-h-16 flex-wrap items-center justify-center gap-x-5 gap-y-1">
					{#if view.paused}
						<span
							class="paused-banner rounded-full border border-gold bg-ink px-4 py-1 text-s whitespace-nowrap text-gold-light [box-shadow:var(--elevation-1)] phone:px-3 phone:text-xs"
							role="status"
							data-paused-banner
						>
							Dealing paused by host
						</span>
					{/if}
					{#if hand && !result}
						<span class="sprite pot-pile" aria-hidden="true"></span>
						{#key hand.pot}
							<span class="pot animate-bump text-gold-light text-shadow-ink">
								Pot {fmt(hand.pot)}
							</span>
						{/key}
					{/if}
				</div>
				<!-- On a phone the board's places overlap by --lap; that much is cut off each
				     empty slot's drawn edge, so the row reads as single edges, as the replay's does.
				     --lap is 6px, or more where five cards would not fit inside the felt's rail: a
				     card's unit snaps to whole device pixels, so at 1.5 device pixels per CSS pixel
				     a card is a third wider than at 1 or 2 (P6A.19). On a phone upright the felt
				     fills the window but for the page's 4px sides and the 16px rail, hence
				     100vw − 40px; wider windows never need more than 6px. 355 is five cards' width
				     in card units. -->
				{#if secondBoard}
					<div class="rit-boards grid justify-items-center gap-1" data-rit-boards>
						<span class="text-xs text-gold-light text-shadow-ink">Board 1</span>
						<div
							class="board flex gap-4 lap:gap-2 phone:gap-0 phone:[&>.card]:[--lap:max(6px,(355_*_var(--card-a)_-_100vw_+_40px)_/_4)] phone:[&>.card+.card]:ml-[calc(-1*var(--lap))] phone:[&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]"
							role="group"
							aria-label="Board 1"
							data-board="1"
						>
							{#each board as card, i (i)}
								<TableCard {card} />
							{/each}
						</div>
						<span class="text-xs text-gold-light text-shadow-ink">Board 2</span>
						<div
							class="board board-second flex gap-4 lap:gap-2 phone:gap-0 phone:[&>.card]:[--lap:max(6px,(355_*_var(--card-a)_-_100vw_+_40px)_/_4)] phone:[&>.card+.card]:ml-[calc(-1*var(--lap))] phone:[&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]"
							role="group"
							aria-label="Board 2"
							data-board="2"
						>
							{#each secondBoard as card, i (i)}
								<TableCard {card} />
							{/each}
						</div>
					</div>
				{:else}
					<div
						class="board flex gap-4 lap:gap-2 phone:gap-0 phone:[&>.card]:[--lap:max(6px,(355_*_var(--card-a)_-_100vw_+_40px)_/_4)] phone:[&>.card+.card]:ml-[calc(-1*var(--lap))] phone:[&>.card+.slot]:[clip-path:inset(0_0_0_var(--lap))]"
						role="group"
						aria-label="Board"
					>
						{#each board as card, i (i)}
							{@const isWin = card ? hl.board.has(cardKey(card)) : false}
							<TableCard {card} highlight={isWin} dimmed={hl.active && Boolean(card) && !isWin} />
						{/each}
					</div>
				{/if}
				{#if rabbitHunt && rabbitCards.length > 0}
					<div
						class="rabbit-hunt-reveal grid justify-items-center gap-1 rounded-[8px] border border-dashed border-gold bg-[rgb(12_13_21/0.92)] px-3 py-1.5"
						role="status"
						data-rabbit-hunt
					>
						<span class="text-xs text-gold-light">
							Rabbit hunt ({rabbitStreetLabel(rabbitHunt.street)}) · pot unchanged
						</span>
						<div class="flex gap-2 [--k:0.75] phone:[--k:0.65]">
							{#each rabbitCards as card (cardKey(card))}
								<TableCard {card} />
							{/each}
						</div>
					</div>
				{/if}
				<div
					class="result min-h-14 text-gold text-shadow-ink phone:max-w-[300px] phone:text-s pocket:max-w-[calc(100vw-208px)]"
					role="status"
				>
					{#if ritRunLines.length > 0}
						{#each ritRunLines as line (line.run)}
							<div data-rit-run={line.run}>{line.text}</div>
						{/each}
					{:else}
						{#each winners as line (line.key)}<div>{line.text}</div>{/each}
					{/if}
				</div>
			</div>
			{#each view.seats as info, seat (seat)}
				{#if info}
					{@const seatNote =
						info.kind === 'human' && seat !== mine ? playerNotes.get(info.ref) : null}
					<NlSeat
						{info}
						place={placeClass(seat, mine, count)}
						side={sideClass(seat, mine, count)}
						me={seat === mine}
						button={hand?.button === seat}
						turn={inHand ? view.turn : null}
						{now}
						won={result ? (result.winnings[seat] ?? 0) : 0}
						reaction={connection.reactions[seat]?.text ?? null}
						relation={relationText(connection.relationOf(info.ref))}
						voice={voice.seat(seat, info.ref, seat === mine)}
						madeHand={seat === mine ? madeHand : null}
						actionPill={actionBadges[seat]?.badge ?? null}
						winningCards={hl.seats.get(seat) ?? null}
						showdownDim={hl.active && Boolean(info.cards)}
						timeBank={seat === mine ? myTimeBank : null}
						bigBlind={view.settings.big_blind}
						displayInBb={preferences.displayInBb}
						noteTag={seatNote?.tag ?? null}
						noteText={seatNote?.note ?? null}
						bounty={seatBounties.get(seat) ?? null}
						onselect={info.kind === 'human' && seat !== mine ? () => pick(seat) : undefined}
					/>
					{#if info.bet > 0 && !result}
						{#key info.bet}
							<div class="{bet} {betClass(seat, mine, count)}">
								<span
									class="sprite chip size-11 phone:size-7 {chipFor(
										info.bet,
										view.settings.big_blind
									)}"
									aria-hidden="true"
								></span>
								<span>Bet {fmt(info.bet)}</span>
							</div>
						{/key}
					{/if}
				{:else if emptyAt(view, seat) === 'mine' || emptyAt(view, seat) === 'held'}
					<div class="held border-amber-dark text-amber {empty} {placeClass(seat, mine, count)}">
						{EMPTY_SEAT_TEXT[emptyAt(view, seat)]}
					</div>
				{:else if emptyAt(view, seat) === 'open' && !view.tournament}
					<button
						type="button"
						class="{openSeat} {placeClass(seat, mine, count)}"
						disabled={seating || short}
						onclick={() => seatTask(() => connection.holdSeat(seat))}
					>
						{EMPTY_SEAT_TEXT.open}<span class="sr-only">, seat {seat + 1}</span>
					</button>
				{:else}
					<div
						class="border-felt-light text-haze {empty} {placeClass(seat, mine, count)}"
						aria-hidden="true"
					>
						{EMPTY_SEAT_TEXT.empty}
					</div>
				{/if}
			{/each}
			{#each ghosts as ghost (ghost.id)}
				<span
					class={[
						'ghost pointer-events-none absolute z-2 size-11 -translate-1/2 phone:size-7',
						ghost.kind === 'collect' ? 'animate-collect' : 'animate-award',
						ghost.at
					]}
					aria-hidden="true"
					onanimationend={(e) => e.target === e.currentTarget && landed(ghost.id)}
				>
					<span class="sprite chip block size-full {ghost.chip}"></span>
				</span>
			{/each}
		</div>
	</div>

	<!-- The dock keeps its height whether or not it is the viewer's turn, so nothing below it moves
	     when the action panel opens. On a wide screen it is tall enough for the panel and, under
	     it, the boxes for acting ahead of the turn (P6.5). -->
	<div
		class={[
			'dock grid content-start outline-none',
			compact
				? 'col-1 min-h-[168px] grid-rows-[auto_1fr]'
				: 'col-2 row-2 min-h-132 grid-rows-[auto_1fr] tall:sticky tall:bottom-0 tall:z-5 tall:col-1 tall:min-h-0 tall:pb-[env(safe-area-inset-bottom)] phone:row-6 side:static side:col-2 side:row-3 side:grid-rows-none side:min-h-[calc(176px_+_env(safe-area-inset-bottom))] side:content-end',
			!compact && (review ? 'tall:row-5' : 'tall:row-4'),
			!compact &&
				myTurn &&
				'tall:bg-[linear-gradient(to_bottom,transparent,var(--color-night)_12px)]'
		]}
		tabindex="-1"
		bind:this={dock}
	>
		{#if !me}
			<div
				class="join ui-inset grid justify-items-center gap-5 px-6 pt-5 pb-6 text-center text-mist"
				role="group"
				aria-label={view.tournament ? 'Watching tournament' : 'Take a seat'}
			>
				{#if view.tournament}
					<p role="status">
						{view.tournament.status === 'registering'
							? 'You are watching. Register from the lobby to take a seat.'
							: 'You are watching this tournament.'}
					</p>
					<div class="flex flex-wrap items-center justify-center gap-3">
						{#if tourneyDetail?.viewer.can_reentry}
							<button
								type="button"
								class="ui-btn small amber reentry-btn"
								disabled={tourneyDockBusy}
								onclick={reentryFromDock}
							>
								Re-enter · {buyInChoice(tourneyDetail.buy_in)}
							</button>
						{/if}
						<a
							class="ui-btn small blue no-underline"
							href={resolve('/tournaments/[id]', { id: tournamentHrefId })}
						>
							Tournament lobby
						</a>
					</div>
					{#if tourneyDockError}
						<p class="text-s text-red-light" role="alert">{tourneyDockError}</p>
					{/if}
				{:else if hold?.ready}
					<p role="status">{joinLine(view, holdLeft, short)}</p>
					{#if ratHoleText}
						<p
							class="rat-hole-note rounded-[6px] border border-gold bg-ink px-3 py-2 text-s text-gold-light"
							role="status"
							data-rat-hole-notice
						>
							{ratHoleText}
						</p>
					{/if}
					<form
						class="buy-in flex flex-wrap items-center justify-center gap-4"
						onsubmit={(e) => {
							e.preventDefault();
							connection.sit(hold!.seat, Math.floor(buyIn));
						}}
					>
						<label>
							<span class="sr-only">Buy-in</span>
							<input
								class="ui-field w-65 text-right"
								type="number"
								inputmode="numeric"
								min={effectiveMin}
								max={view.settings.max_buy_in}
								step="1"
								bind:value={buyIn}
							/>
						</label>
						<button type="submit" class="ui-btn amber" disabled={short || !connection.connected}>
							Sit down
						</button>
						<button
							type="button"
							class="ui-btn small"
							disabled={seating}
							onclick={() => seatTask(() => connection.giveUpHold())}
						>
							Give up
						</button>
					</form>
					<p class="hint text-s text-haze">
						{ratHoled
							? `Buy in for ${chips(effectiveMin)} to ${chips(view.settings.max_buy_in)} play chips.`
							: buyInHint(view)}
					</p>
				{:else if hold}
					<p role="status">{joinLine(view, holdLeft, short)}</p>
					{#if ratHoleText}
						<p
							class="rat-hole-note rounded-[6px] border border-gold bg-ink px-3 py-2 text-s text-gold-light"
							role="status"
							data-rat-hole-notice
						>
							{ratHoleText}
						</p>
					{/if}
					<button
						type="button"
						class="ui-btn small"
						disabled={seating}
						onclick={() => seatTask(() => connection.giveUpHold())}
					>
						Give up the seat
					</button>
				{:else if view.you.waitlist_position !== null}
					<p role="status">{joinLine(view, holdLeft, short)}</p>
					<button
						type="button"
						class="ui-btn small"
						disabled={seating}
						onclick={() => seatTask(() => connection.leaveWaitlist(view.table_id))}
					>
						Leave the line
					</button>
				{:else}
					<p role="status">{joinLine(view, holdLeft, short)}</p>
					{#if ratHoleText}
						<p
							class="rat-hole-note rounded-[6px] border border-gold bg-ink px-3 py-2 text-s text-gold-light"
							role="status"
							data-rat-hole-notice
						>
							{ratHoleText}
						</p>
					{/if}
					{#if room}
						<button
							type="button"
							class="ui-btn amber"
							disabled={seating || short}
							onclick={() => seatTask(() => connection.takeSeat(view.table_id))}
						>
							Sit down
						</button>
					{:else}
						<button
							type="button"
							class="ui-btn amber"
							disabled={seating || short}
							onclick={() => seatTask(() => connection.joinWaitlist(view.table_id))}
						>
							Join the waitlist
						</button>
					{/if}
				{/if}
			</div>
		{:else if view.you.legal && hand && view.turn}
			<ActionPanel
				legal={view.you.legal}
				{hand}
				turnSeq={view.turn.seq}
				disabled={!connection.connected || connection.pending}
				keys={preferences.shortcuts && focused}
				bigBlind={view.settings.big_blind}
				displayInBb={preferences.displayInBb}
				preflopPresets={preferences.preflopPresets}
				postflopPresets={preferences.postflopPresets}
				onact={(action, amount) => {
					if (view.practice && liveCoach && hand) {
						pendingFeedback = { handNo: hand.hand_no, actionIndex: hand.actions.length };
					}
					connection.act(action, amount);
				}}
			/>
		{:else if busted && view.practice}
			<div
				class="waiting refill ui-inset grid min-h-32 place-items-center gap-4 px-6 py-4 text-center text-mist phone:min-h-28 phone:text-s"
				role="group"
				aria-label="Out of practice chips"
			>
				<p role="status">You are out of practice chips.</p>
				<button
					type="button"
					class="ui-btn amber"
					disabled={!connection.connected}
					onclick={() => connection.refill()}
				>
					{refillText(view)}
				</button>
				{#if result && hand && dealtIn}
					<button
						type="button"
						class="ui-btn small"
						disabled={reviewLoading}
						onclick={() => openReview(hand.hand_no)}
					>
						Review hand
					</button>
				{/if}
			</div>
		{:else}
			{#if ritVote}
				<div
					class="rit-offer ui-gold grid justify-items-center gap-3 px-5 py-3 text-center text-paper"
					role="group"
					aria-label="Run it twice"
					data-rit-offer
				>
					<div class="flex flex-wrap items-center justify-center gap-x-3 gap-y-1">
						<strong class="text-gold-light text-shadow-ink">Run it twice?</strong>
						<span class="text-s text-gold-light" data-rit-countdown>{ritSecondsLeft}s</span>
						<span class="text-s text-paper-shade" data-rit-progress>
							{ritVote.accepted.length}/{ritVote.seats.length} accepted
						</span>
					</div>
					{#if ritVote.can_vote}
						<div class="flex flex-wrap items-center justify-center gap-3">
							<button
								type="button"
								class="ui-btn small green"
								disabled={!connection.connected}
								onclick={() => connection.runItTwiceVote(true)}
							>
								Yes
							</button>
							<button
								type="button"
								class="ui-btn small red"
								disabled={!connection.connected}
								onclick={() => connection.runItTwiceVote(false)}
							>
								No
							</button>
						</div>
					{:else if mine !== null && ritVote.accepted.includes(mine)}
						<p class="text-s text-green-light" role="status">
							You voted Yes — waiting for other all-in players…
						</p>
					{:else}
						<p class="text-s text-mist" role="status">
							All-in players are voting on running it twice…
						</p>
					{/if}
				</div>
			{:else if offersPre && preOptions.length > 0}
				<!-- Above the waiting line where the dock stands at the screen's foot, and at the
				     dock's foot on a wide screen: where the panel's sizes and slider rise, never
				     where Fold, Call or Raise land. -->
				<div
					class="pre-actions order-2 flex flex-wrap items-center justify-center gap-2 self-end pt-4 tall:order-first tall:pt-0 tall:pb-8 side:order-first side:pt-0 side:pb-6"
					role="group"
					aria-label="Before your turn"
				>
					{#each preOptions as option (option.id)}
						<label
							class="ui-btn small flex cursor-pointer items-center gap-2 px-3 text-s phone:px-2 phone:text-xs"
							title={option.hint}
						>
							<input
								type="checkbox"
								class="size-8 accent-gold"
								checked={sameSafePreAction(preAction, option.choice)}
								onchange={(e) => choosePre(option.choice, e.currentTarget.checked)}
							/>
							{option.label}
						</label>
					{/each}
				</div>
			{/if}
			{#if !ritVote}
				<div
					class="waiting ui-inset flex min-h-32 flex-wrap items-center justify-center gap-x-4 gap-y-2 px-6 py-2 text-center text-mist phone:min-h-28 phone:py-1 phone:text-s"
				>
					<p role="status">
						{view.paused && !inHand ? 'Dealing paused by host.' : dockLine(view) || '\u00a0'}
					</p>
					{#if bankReserve}
						<span
							class="time-bank rounded-full bg-deep-slate px-3 py-0 text-xs leading-8 whitespace-nowrap text-mist"
							title="Time bank reserve"
							data-time-bank
						>
							{bankReserve}
						</span>
					{/if}
					{#if canShow}
						<button
							type="button"
							class="ui-btn small amber"
							disabled={!connection.connected}
							onclick={() => connection.showCards()}
						>
							Show cards
						</button>
					{/if}
					{#if canMuck}
						<button
							type="button"
							class="ui-btn small"
							disabled={!connection.connected}
							onclick={() => connection.muckCards()}
						>
							Muck
						</button>
					{/if}
					{#if canRabbitHunt}
						<button
							type="button"
							class="ui-btn small blue rabbit-hunt-btn"
							disabled={!connection.connected}
							onclick={() => connection.rabbitHunt()}
						>
							Rabbit hunt
						</button>
					{/if}
					{#if result && hand && dealtIn}
						<button
							type="button"
							class="ui-btn small"
							disabled={reviewLoading}
							onclick={() => openReview(hand.hand_no)}
						>
							Review hand
						</button>
					{/if}
				</div>
			{/if}
		{/if}
	</div>

	{#if me}
		<div
			class={[
				'tools flex max-w-full min-w-0 flex-wrap items-center justify-center gap-4',
				compact
					? 'col-1 gap-2'
					: 'col-2 row-3 tall:col-1 tall:row-2 tall:justify-start phone:min-h-(--zone) phone:content-start phone:justify-center phone:gap-3 phone:pt-2 side:col-2 side:row-2 side:max-h-[76px] side:min-h-0 side:gap-2 side:overflow-y-auto side:pt-0',
				!compact && (review ? 'phone:row-4' : 'phone:row-3')
			]}
		>
			<!-- The buttons themselves. Everywhere but an upright phone the row is no box of its own
			     and they are the tools' own items, wrapping as they did. On an upright phone
			     (`pocket:`) they are one row that scrolls sideways: at a cash table they wrapped to a
			     second row, which the waiting strip covered. A scrolling box cuts what it holds at
			     its edge, and a button draws its edge and shadow outside its box, so the row is
			     padded by them and takes the padding back from its own height. A phone held
			     sideways (`side:`) has the same row in its column, where a second row stood half
			     cut at the foot of the tools' 76px; there the padding is the edge alone, since the
			     tools' own box would cut anything drawn above it. -->
			<div
				class="tool-row [display:contents] pocket:flex pocket:min-w-0 pocket:flex-[1_1_100%] pocket:items-center pocket:justify-center-safe pocket:gap-3 pocket:overflow-x-auto pocket:px-px pocket:py-2 pocket:-my-2 pocket:[scrollbar-width:none] pocket:*:shrink-0 side:flex side:min-w-0 side:flex-[1_1_100%] side:items-center side:justify-center-safe side:gap-2 side:overflow-x-auto side:p-px side:[scrollbar-width:none] side:*:shrink-0"
			>
				{#if view.you.sitting_out || view.you.sitting_out_next}
					<button type="button" class="ui-btn small green" onclick={() => connection.sitIn()}>
						I’m back
					</button>
				{:else}
					<button type="button" class="ui-btn small" onclick={() => connection.sitOut()}>
						<span>Sit out<span class="pocket:sr-only side:sr-only">&#32;next hand</span></span>
					</button>
					{#if isCashTable && !me.leaving}
						<label
							class={[
								'ui-btn small sit-out-next-bb flex cursor-pointer items-center gap-2 px-3',
								view.you.sit_out_next_bb && 'outline-2 outline-gold text-gold-light'
							]}
							data-sit-out-next-bb={view.you.sit_out_next_bb ? 'true' : 'false'}
						>
							<input
								type="checkbox"
								class="size-8 accent-gold"
								checked={Boolean(view.you.sit_out_next_bb)}
								disabled={!connection.connected}
								onchange={(e) => connection.sitOutNextBb(e.currentTarget.checked)}
							/>
							<span class="side:sr-only">Sit out next BB</span><span
								class="hidden side:inline"
								aria-hidden="true"
							>
								Next BB
							</span>
						</label>
					{/if}
				{/if}
				{#if view.practice && opponents.length > 1}
					<button
						type="button"
						class="ui-btn small"
						aria-expanded={choosing}
						aria-controls="opponents"
						onclick={() => (choosing = !choosing)}
					>
						Opponent
					</button>
					{#if arriving}
						<span class={note} role="status">{arriving.label} sits down after this hand</span>
					{/if}
					{#if opponentError}<span class="text-s text-red-light" role="alert">
							{opponentError}
						</span>{/if}
				{/if}
				<button
					type="button"
					class="ui-btn small"
					aria-expanded={reacting}
					aria-controls="reactions"
					onclick={() => (reacting = !reacting)}
				>
					React
				</button>
				<!-- React stands beside the first button, and the rebuy after them: where the row is
			     too narrow for all three, the amount and its button wrap together. The rows a
			     button opens come last, whatever opened them. -->
				{#if rebuyRoom > 0 && !me.leaving && isCashTable}
					<form
						class="rebuy flex items-center gap-3"
						onsubmit={(e) => {
							e.preventDefault();
							connection.rebuy(Math.floor(rebuyAmount));
						}}
					>
						<label>
							<span class="sr-only">Rebuy amount</span>
							<input
								class="ui-field w-60 text-right phone:min-h-20 phone:w-42"
								type="number"
								inputmode="numeric"
								min="1"
								max={Math.max(1, maxRebuy)}
								step="1"
								bind:value={rebuyAmount}
							/>
						</label>
						<button
							type="submit"
							class="ui-btn small"
							disabled={maxRebuy <= 0 || !connection.connected}
						>
							Rebuy
						</button>
					</form>
				{/if}
				{#if isCashTable && !me.leaving}
					<button
						type="button"
						class={[
							'ui-btn small auto-rebuy-open',
							autoRebuyTag && 'outline-2 outline-gold text-gold-light'
						]}
						aria-expanded={autoRebuyOpen}
						aria-controls="auto-rebuy-panel"
						data-auto-rebuy-mode={view.you.auto_rebuy?.mode ?? 'off'}
						onclick={toggleAutoRebuy}
					>
						Auto-top-up{#if autoRebuyTag}
							· {autoRebuyTag}{/if}
					</button>
				{/if}
				{#if pendingRebuyText(view)}
					<span class={note}>{pendingRebuyText(view)}</span>
				{/if}
			</div>
			<!-- The rows a button opens, each the tools' full width, under the buttons. -->
			{#if view.practice && opponents.length > 1 && choosing}
				<div
					id="opponents"
					class="opponents order-last flex flex-[1_1_100%] flex-wrap justify-center gap-3 tall:justify-start phone:justify-center"
					role="group"
					aria-label="Practice opponent"
				>
					{#each opponents as option (option.kind)}
						<button
							type="button"
							class="ui-btn small"
							aria-pressed={option.kind === (asked ?? opponent)}
							disabled={!connection.connected || option.kind === (asked ?? opponent)}
							onclick={() => playAgainst(option.kind)}
						>
							{option.label}
						</button>
					{/each}
				</div>
			{/if}
			{#if isCashTable && !me.leaving && autoRebuyOpen}
				<form
					id="auto-rebuy-panel"
					class="auto-rebuy-panel ui-inset order-last grid flex-[1_1_100%] gap-3 p-4 text-left text-mist"
					aria-label="Auto-top-up"
					onsubmit={saveAutoRebuy}
				>
					<div class="flex flex-wrap items-end gap-3">
						<label class="grid min-w-[140px] flex-1 gap-1">
							<span class="text-xs text-paper-shade">Auto-top-up mode</span>
							<select
								class="ui-field w-full text-s"
								aria-label="Auto-top-up mode"
								bind:value={autoRebuyMode}
							>
								<option value="off">Off</option>
								<option value="below_threshold">Below threshold</option>
								<option value="full_stack">Full stack</option>
							</select>
						</label>
						{#if autoRebuyMode === 'below_threshold'}
							<label class="grid w-44 gap-1">
								<span class="text-xs text-paper-shade">Below (chips)</span>
								<input
									class="ui-field w-full text-right text-s"
									type="number"
									inputmode="numeric"
									min="1"
									max={view.settings.max_buy_in}
									step="1"
									bind:value={autoRebuyThreshold}
								/>
							</label>
						{/if}
						{#if autoRebuyMode !== 'off'}
							<label class="grid w-44 gap-1">
								<span class="text-xs text-paper-shade">Target stack</span>
								<input
									class="ui-field w-full text-right text-s"
									type="number"
									inputmode="numeric"
									min="1"
									max={view.settings.max_buy_in}
									step="1"
									bind:value={autoRebuyTarget}
								/>
							</label>
						{/if}
						<button type="submit" class="ui-btn small amber" disabled={!connection.connected}>
							Save
						</button>
					</div>
					<p class="text-xs text-haze">
						Automatically tops up between hands from your play-chip wallet (max {chips(
							view.settings.max_buy_in
						)}).
					</p>
				</form>
			{/if}
			{#if reacting}
				<div
					id="reactions"
					class="reactions order-last flex flex-[1_1_100%] flex-wrap justify-center gap-3 tall:justify-start phone:justify-center pocket:flex-nowrap pocket:justify-start pocket:overflow-x-auto pocket:px-px pocket:py-2 pocket:-my-2 pocket:[scrollbar-width:none]"
					role="group"
					aria-label="Reactions"
				>
					{#each REACTIONS as option (option.kind)}
						<button
							type="button"
							class="ui-btn small"
							disabled={!connection.connected}
							onclick={() => connection.react(option.kind)}
						>
							{option.text}
						</button>
					{/each}
				</div>
			{/if}
		</div>
	{:else}
		<!-- The zone is kept for someone watching too: the offer of a seat stands in it. -->
		<div
			class="zone hidden phone:block phone:min-h-(--zone) {review
				? 'phone:row-4'
				: 'phone:row-3'} side:hidden"
			aria-hidden="true"
		></div>
	{/if}

	{#if review}
		<section
			class="review ui-inset col-2 row-4 grid content-start gap-4 self-start p-4 tall:col-1 tall:row-3 phone:row-2 side:col-span-full side:row-4 side:mt-4"
			aria-label="Hand review"
			tabindex="-1"
			bind:this={reviewPanel}
		>
			<div class="grid scroll-mt-4 gap-1" bind:this={reviewHead}>
				<div class="flex items-center justify-between gap-4">
					<h2 class="text-m text-gold text-shadow-ink">Hand #{review.hand.hand_no}</h2>
					<button type="button" class="ui-btn small" onclick={closeReview}>Close</button>
				</div>
				<!-- Always one line, so the steps below never move when the turn comes round. -->
				<p class="min-h-[21px] truncate text-s text-paper-shade">
					{#if reviewClock}
						<span class="text-gold-light" role="status">Your turn at the table</span>
						<span aria-hidden="true">
							· {reviewClock.bank ? 'time bank ' : ''}{reviewClock.seconds}s
						</span>
					{:else}
						{review.hand.practice ? 'Practice · ' : ''}Blinds {chips(
							review.hand.small_blind
						)}/{chips(review.hand.big_blind)}
					{/if}
				</p>
			</div>
			<HandReplay
				detail={review}
				{lifelikeAvailable}
				seatRefs={liveSeatRefs}
				onreplay={replayFromReview}
			/>
		</section>
	{:else if !compact}
		<section
			class="log ui-inset col-2 row-4 max-h-[440px] min-h-60 self-stretch overflow-auto p-4 lap:max-h-[360px] tall:col-1 tall:row-5 tall:max-h-[220px] phone:row-4 phone:max-h-none side:col-span-full side:mt-4"
			aria-label="Hand log"
		>
			<div class="mb-3 flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
				<h2 class="text-m text-gold text-shadow-ink">Hand log</h2>
				{#if onaddtable}
					<button
						type="button"
						class="ui-btn small add-table-btn hidden pocket:inline-flex side:inline-flex"
						data-add-table
						onclick={onaddtable}
					>
						+ Table
					</button>
				{/if}
				{#if isPrivateHost}
					<button
						type="button"
						class={['ui-btn small host-open hidden pocket:inline-flex', view.paused && 'amber']}
						aria-expanded={hostOpen}
						aria-controls="table-host"
						onclick={toggleHost}
					>
						Host{#if view.paused}
							· Paused{/if}
					</button>
				{/if}
				<button
					type="button"
					class="ui-btn small settings-open hidden pocket:ml-auto pocket:inline-flex"
					aria-expanded={settingsOpen}
					aria-controls="table-settings"
					onclick={toggleSettings}
				>
					Settings
				</button>
				{#if me}
					<button
						type="button"
						class="ui-btn small"
						title={reviewable ? undefined : 'No hand has finished here yet'}
						disabled={!reviewable || reviewLoading}
						bind:this={reviewButton}
						onclick={() => openReview(result && hand && dealtIn ? hand.hand_no : null)}
					>
						Review last hand
					</button>
				{/if}
			</div>
			<ol class="grid gap-2 text-s text-mist">
				{#each lines as line (line.key)}<li class="first:text-paper">{line.text}</li>{/each}
			</ol>
		</section>
	{/if}
	{#if !compact}
		<div
			class="play-money col-span-full row-5 flex flex-col items-center gap-2 text-center text-s text-haze tall:row-6 phone:row-5 side:mt-4"
		>
			<div class="flex flex-wrap items-center justify-center gap-x-4 gap-y-1">
				<p>Play chips only: they can never be bought, sold or cashed out.</p>
				{#if hand?.commitment}
					<button
						type="button"
						class="deal-pill inline-flex cursor-pointer items-center gap-2 rounded-full border border-deep-slate bg-ink px-3 py-1 text-xs text-mist hover:border-slate hover:text-paper focus-visible:outline-2 focus-visible:outline-gold"
						aria-expanded={dealOpen}
						aria-controls="table-deal"
						onclick={() => (dealOpen = !dealOpen)}
					>
						<span>Deal #{hand.hand_no}</span>
						<code class="font-mono text-green-light">{hand.commitment.slice(0, 8)}…</code>
					</button>
				{/if}
			</div>
			{#if hand?.commitment && dealOpen}
				<div
					id="table-deal"
					class="deal-drawer ui-inset flex max-w-[680px] flex-wrap items-center justify-center gap-3 px-4 py-2 text-xs text-mist"
					role="region"
					aria-label="Deal commitment"
				>
					<span>Sealed deck commitment:</span>
					<code class="commitment font-mono wrap-anywhere text-green-light">{hand.commitment}</code>
					<button type="button" class="ui-btn small" onclick={copyCommitment}>
						{dealCopied ? 'Copied' : 'Copy'}
					</button>
					<a class="text-gold-light" href={resolve('/fairness')}>How it works</a>
				</div>
			{/if}
		</div>
	{/if}
</section>
