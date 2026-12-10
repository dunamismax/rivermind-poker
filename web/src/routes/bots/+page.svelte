<script lang="ts">
	// The bots and how the trained one was measured (P5.7a, D-7): every strength
	// claim on the site links here, and this page shows the published evaluation
	// of each champion in the registry this build was made with
	// (docs/models.md, src/lib/champions.json).
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import ContentLinks from '#lib/components/ContentLinks.svelte';
	import PageMeta from '#lib/components/PageMeta.svelte';
	import PolicyLinks from '#lib/components/PolicyLinks.svelte';
	import registry from '#lib/champions.json';
	import {
		BOT_CAVEATS,
		BOTS_LEAD,
		EASY_MEDIUM_REPORT_PATH,
		HARD_ADAPTATION_ABOUT,
		HARD_ADAPTATION_REPORT_PATH,
		LIFELIKE_ABOUT,
		LIFELIKE_REPORT_PATH,
		measuredText,
		REPOSITORY as SOURCE,
		SIMPLE_BOTS
	} from '#lib/nl/content.ts';
	import { winRate } from '#lib/nl/faces.ts';
	import {
		LIFELIKE_EVAL,
		LIFELIKE_EVAL_SEED,
		LIFELIKE_HUMAN_LIKENESS,
		LIFELIKE_SESSION_READS,
		LIFELIKE_VS_SEARCH,
		holdsZero,
		lifelikeNllCut
	} from '#lib/nl/lifelike-eval.ts';

	const REPOSITORY = `${SOURCE}/docs`;
	const OPPONENTS: Record<string, string> = {
		heuristic: 'RiverMind Easy',
		calling_station: 'Calling bot',
		random: 'Random bot',
		min_bettor: 'Min-bet probe',
		shover: 'Shove probe'
	};
	interface Row {
		opponent: string;
		name: string | null;
		stack_bb: number;
		hands: number;
		bb_per_100: number;
		ci95: number[];
		gate: boolean;
	}
	interface Level {
		share: number;
		recorded: string;
		evaluation: { report: string; deals: number; seed: number; results: Row[] };
	}
	interface Search {
		level: string;
		recorded: string;
		settings?: { safety?: string };
		value_net?: { file: string; format: string; parameters: number; sha256: string };
		evaluation: { report: string; deals: number; seed: number; results: Row[] };
		lbr: {
			report: string;
			lbr_bb_per_100: number;
			ci95: number[];
			blueprint_lbr_bb_per_100: number;
		};
		/** The owner's decision that the gate read AIVAT's intervals (D-38), and those intervals. */
		gate?: {
			interval: string;
			by: string;
			results: { opponent: string; bb_per_100: number; ci95: number[] }[];
		};
	}
	/** Published P10.2 Coherent Medium 100 bb results (`docs/evaluations/easy-medium-v2.md`, D-7). */
	const COHERENT_MEDIUM_V2: Record<string, { deals: number; results: Row[] }> = {
		'hu-m1-s0-1024m': {
			deals: 6_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 89.46,
					ci95: [64.8, 114.11],
					gate: true
				},
				{
					opponent: 'calling_station',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 314.2,
					ci95: [291.51, 336.88],
					gate: true
				},
				{
					opponent: 'shover',
					name: null,
					stack_bb: 100,
					hands: 6_000,
					bb_per_100: 263.01,
					ci95: [182.07, 343.95],
					gate: false
				},
				{
					opponent: 'hard',
					name: 'hu-m1-s0-1024m',
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: -60.29,
					ci95: [-84.97, -35.61],
					gate: false
				}
			]
		},
		'hu-m2-s0-1500m': {
			deals: 6_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 69.51,
					ci95: [45.19, 93.83],
					gate: true
				},
				{
					opponent: 'hard',
					name: 'hu-m2-s0-1500m',
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: -70.45,
					ci95: [-95.68, -45.22],
					gate: false
				}
			]
		},
		'hu-m2-s0-3500m': {
			deals: 6_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 81.89,
					ci95: [57.97, 105.81],
					gate: true
				},
				{
					opponent: 'calling_station',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 310.19,
					ci95: [287.79, 332.59],
					gate: true
				},
				{
					opponent: 'shover',
					name: null,
					stack_bb: 100,
					hands: 6_000,
					bb_per_100: 268.43,
					ci95: [187.32, 349.53],
					gate: false
				},
				{
					opponent: 'hard',
					name: 'hu-m2-s0-3500m',
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: -68.54,
					ci95: [-93.43, -43.65],
					gate: false
				}
			]
		},
		'6max-s2-s0-6000m': {
			deals: 4_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 24_000,
					bb_per_100: 78.74,
					ci95: [50.13, 107.35],
					gate: true
				},
				{
					opponent: 'calling_station',
					name: null,
					stack_bb: 100,
					hands: 24_000,
					bb_per_100: 1007.33,
					ci95: [902.61, 1112.04],
					gate: true
				},
				{
					opponent: 'shover',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 514.05,
					ci95: [387.7, 640.39],
					gate: false
				},
				{
					opponent: 'hard',
					name: '6max-s2-s0-6000m',
					stack_bb: 100,
					hands: 24_000,
					bb_per_100: -33.79,
					ci95: [-52.23, -15.35],
					gate: false
				}
			]
		},
		'6max-s1-s0-3600m': {
			deals: 4_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 24_000,
					bb_per_100: 70.6,
					ci95: [41.67, 99.54],
					gate: true
				},
				{
					opponent: 'calling_station',
					name: null,
					stack_bb: 100,
					hands: 24_000,
					bb_per_100: 1097.31,
					ci95: [996.72, 1197.89],
					gate: true
				},
				{
					opponent: 'shover',
					name: null,
					stack_bb: 100,
					hands: 12_000,
					bb_per_100: 517.17,
					ci95: [390.91, 643.44],
					gate: false
				},
				{
					opponent: 'hard',
					name: '6max-s1-s0-3600m',
					stack_bb: 100,
					hands: 24_000,
					bb_per_100: -41.5,
					ci95: [-60.2, -22.81],
					gate: false
				}
			]
		},
		'9max-s2-s0-12000m': {
			deals: 4_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 36_000,
					bb_per_100: 45.61,
					ci95: [20.69, 70.52],
					gate: true
				},
				{
					opponent: 'calling_station',
					name: null,
					stack_bb: 100,
					hands: 36_000,
					bb_per_100: 1214.48,
					ci95: [1128.7, 1300.25],
					gate: true
				},
				{
					opponent: 'shover',
					name: null,
					stack_bb: 100,
					hands: 18_000,
					bb_per_100: 569.18,
					ci95: [439.45, 698.92],
					gate: false
				},
				{
					opponent: 'hard',
					name: '9max-s2-s0-12000m',
					stack_bb: 100,
					hands: 36_000,
					bb_per_100: -50.2,
					ci95: [-67.31, -33.1],
					gate: false
				}
			]
		},
		'9max-o1-e50-s0': {
			deals: 4_000,
			results: [
				{
					opponent: 'heuristic',
					name: null,
					stack_bb: 100,
					hands: 36_000,
					bb_per_100: 117.13,
					ci95: [90.85, 143.41],
					gate: true
				},
				{
					opponent: 'calling_station',
					name: null,
					stack_bb: 100,
					hands: 36_000,
					bb_per_100: 1832.93,
					ci95: [1727.64, 1938.21],
					gate: true
				},
				{
					opponent: 'shover',
					name: null,
					stack_bb: 100,
					hands: 18_000,
					bb_per_100: 556.68,
					ci95: [427.66, 685.69],
					gate: false
				},
				{
					opponent: 'hard',
					name: '9max-o1-e50-s0',
					stack_bb: 100,
					hands: 36_000,
					bb_per_100: -25.02,
					ci95: [-43.07, -6.97],
					gate: false
				}
			]
		}
	};
	// A champion's difficulty levels (P5.7, rebuilt coherent at P10.2).
	const champions = registry.champions.map((c) => ({
		...c,
		medium: ((c as { levels?: { medium?: Level } }).levels?.medium ?? null) as Level | null,
		mediumV2: COHERENT_MEDIUM_V2[c.name] ?? null,
		// RiverMind Hard's search level (P5.8), in the extract once one passed the raised gate.
		search: ((c as { levels?: { search?: Search } }).levels?.search ?? null) as Search | null,
		// A nine-seat model (P5.6, option 1) plays on the six-seat champion it names.
		buildsOn: ((c as { builds_on?: string }).builds_on ?? null) as string | null,
		// The owner's promotion of a model the gate found even with the one before it (D-30).
		// Served in a newer champion's place by the owner's pin (D-38).
		pinned: ((c as { pinned?: { by: string; note: string; champion: string } }).pinned ?? null) as {
			by: string;
			note: string;
			champion: string;
		} | null,
		override: ((c as { override?: { by: string; note: string; lbr_waived: boolean } }).override ??
			null) as { by: string; note: string; lbr_waived: boolean } | null
	}));
	/**
	 * The table sizes whose champion the table server plays (`loadTrained` and
	 * `MULTIWAY_SERVED` in runtime.ts). A champion of another format is shown
	 * with its evaluation and marked as not offered yet, never as a bot at the
	 * tables (D-7).
	 */
	const SERVED_SEATS = [2, 6, 9];
	/** Whether a six-seat model is offered, so the heads-up one also plays the two-player hands of bigger tables. */
	const multiway = champions.some((c) => c.seats === 6);
	/** The same for Medium, which plays six seats only where the six-seat model's Medium is recorded. */
	const mediumMultiway = champions.some((c) => c.seats === 6 && (c.mediumV2 || c.medium));
	/**
	 * Whether a nine-seat model is offered on the six-seat champion, so that champion plays most
	 * decisions at seven to nine, and its Medium. A legacy nine-seat model on an older six-seat
	 * bundle (D-38) plays those on its own base instead, and a native one plays them itself.
	 */
	const sixName = champions.find((c) => c.seats === 6)?.name;
	const onSix = (c: (typeof champions)[number]) => c.seats === 9 && c.buildsOn === sixName;
	const nine = champions.some(onSix);
	const mediumNine = champions.some((c) => onSix(c) && (c.mediumV2 || c.medium));
	const wordFor = (n: number) =>
		['two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine'][n - 2] ?? String(n);
	/** Which hands a served model plays (P5.7), as a sentence's end. */
	const playsWhat = (seats: number, bigger = multiway, biggest = nine) =>
		seats === 2
			? bigger
				? 'and it plays every hand with two players dealt in: heads-up tables, and the hands at bigger tables where only two are left'
				: 'and it plays tables of 2 seats only'
			: seats === 6 && biggest
				? 'and it plays hands of three to six players, at tables of three to six seats, and almost every decision at tables of seven to nine (below)'
				: seats === 9 && bigger
					? 'and it plays every hand with seven to nine players dealt in; at its tables a hand with three to six dealt in goes to the six-seat model, and one with two to the heads-up model'
					: `and it plays hands of three to ${wordFor(seats)} players, at tables of three to ${wordFor(seats)} seats`;
	const opponentName = (row: { opponent: string; name: string | null }) =>
		row.opponent === 'champion'
			? `The champion before it${row.name ? ` (${row.name})` : ''}`
			: row.opponent === 'blueprint'
				? `The same model without search${row.name ? ` (${row.name})` : ''}`
				: row.opponent === 'hard'
					? `RiverMind Hard${row.name ? ` (${row.name})` : ''}`
					: (OPPONENTS[row.opponent] ?? row.opponent);

	/** RiverMind Lifelike's published matchups (`lifelike-eval.ts`), each with the name the page gives its opponent. */
	const LIFELIKE_OPPONENTS: Record<string, string> = {
		...OPPONENTS,
		medium: 'RiverMind Medium'
	};
	// Heads-up, RiverMind Hard as the site serves it stands under its model alone: the same
	// deals, with Hard searching the hand's later streets.
	const lifelike = LIFELIKE_EVAL.map((format) => ({
		...format,
		rows: format.results.flatMap((row) => {
			const shown = {
				opponent: row.opponent as string,
				hands: row.hands,
				bb_per_100: row.bb_per_100,
				ci95: row.ci95,
				name:
					row.opponent === 'hard'
						? `RiverMind Hard’s model alone (${format.model})`
						: (LIFELIKE_OPPONENTS[row.opponent] ?? row.opponent)
			};
			return row.opponent === 'hard' && format.model === LIFELIKE_VS_SEARCH.model
				? [
						shown,
						{
							opponent: 'hard-search',
							hands: LIFELIKE_VS_SEARCH.hands,
							bb_per_100: LIFELIKE_VS_SEARCH.bb_per_100,
							ci95: LIFELIKE_VS_SEARCH.ci95,
							name: `RiverMind Hard as it plays here, searching (${format.model})`
						}
					]
				: [shown];
		})
	}));
	const searchEven = holdsZero(LIFELIKE_VS_SEARCH.ci95);

	const heading = 'mt-10 mb-3 text-m text-gold-light';
	const list = 'list-disc pl-10 [&>li+li]:mt-3';
	const cell = 'px-3 py-2 text-left align-top lt-460:px-2';
	const number = 'px-3 py-2 text-right align-top whitespace-nowrap lt-460:px-2';
	// A phone has no room for the hands column: every matchup has as many, and the note says how many.
	const wide = `${number} lt-460:hidden`;
	// Where the page has room, every table keeps its columns in the same places.
	const narrow = 'ge-600:w-[16%]';
	const middle = 'ge-600:w-[19%]';
	const broad = 'ge-600:w-[27%]';
	// On a phone the interval breaks after “to”.
	const interval =
		'px-3 py-2 text-right align-top whitespace-nowrap lt-460:px-2 lt-460:whitespace-normal';
</script>

<PageMeta path="/bots" />

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8">
	<article class="ui-panel px-10 pt-8 pb-10 text-mist">
		<h2 class="mb-5 text-l text-gold text-shadow-ink">The bots</h2>
		<p class="lead text-paper">{BOTS_LEAD}</p>

		<section aria-labelledby="simple">
			<h3 id="simple" class={heading}>The simple bots</h3>
			<ul class={list}>
				{#each SIMPLE_BOTS as bot (bot.label)}<li>
						<strong class="text-paper">{bot.label}</strong>
						{bot.text}
					</li>{/each}
			</ul>
			<p class="mt-4 text-s text-haze">
				RiverMind Easy beats the Calling bot and the Shove probe at 40, 100 and 200 bb across 2-, 6-
				and 9-seat tables (+104 to +599 bb/100 against the Shove probe, 0% deep open-shoves and 0%
				river nuts folds) while losing cleanly to RiverMind Medium and Hard.
				<a
					class="text-gold-light"
					href="{SOURCE}/{EASY_MEDIUM_REPORT_PATH}"
					rel="noreferrer external"
				>
					The Easy &amp; Medium evaluation
				</a>
				has every matchup, sizing audit and reproducible command.
			</p>
		</section>

		{#each champions as champion (champion.name)}
			<section aria-labelledby="hard-{champion.format}">
				<h3 id="hard-{champion.format}" class={heading}>RiverMind Hard, {champion.format}</h3>
				{#if champion.buildsOn}
					<p>
						At tables of seven to nine RiverMind Hard plays the six-seat model,
						<code class="text-green-light">{champion.buildsOn}</code>, with one addition. Before the
						flop, the first players to act at a big table sit in seats a six-seat table does not
						have, and their first decision comes from a small table trained for them over {champion.iterations.toLocaleString(
							'en-US'
						)} deals, each choice valued by playing the rest of the hand out with the six-seat model.
						That table is <code class="text-green-light">{champion.name}</code>, promoted on {champion.promoted}.
					</p>
					<p class="mt-5">
						When those early seats all fold, which is most hands, the rest is exactly a six-seat
						hand (folding in turn puts no chips in). When one stays in, the six-seat model plays on
						with the players placed by their order of play, a part that was never trained at nine
						seats. It was measured at full tables of nine.
					</p>
				{:else}
					<p>
						RiverMind Hard is a trained bot. It learned {champion.format} no-limit hold’em by playing
						against itself for {champion.iterations.toLocaleString('en-US')} training iterations, {SERVED_SEATS.includes(
							champion.seats
						)
							? playsWhat(champion.seats)
							: `and it plays tables of ${champion.seats} seats only`}. The model it plays is
						<code class="text-green-light">{champion.name}</code>, promoted on {champion.promoted}.
					</p>
				{/if}
				{#if champion.seats === 6}
					<p class="mt-5">
						A hand with only two players dealt in goes to the heads-up model instead: heads-up is a
						different game, since the button posts the small blind and acts last after the flop. At
						a table of fewer than {wordFor(champion.seats)} it plays as though the first seats to act
						had folded, which is the same game, because folding in turn puts no chips in the pot. It was
						measured at full tables of {wordFor(champion.seats)}.
					</p>
				{/if}
				{#if champion.override}
					<p class="override mt-5 text-paper">
						Served by the owner’s decision ({champion.override.by}). Against the model before it,
						<code class="text-green-light">{champion.replaced}</code>, the promotion gate found it
						even, neither better nor worse, and it passed every other matchup.{champion.override
							.lbr_waived
							? ' The owner also passed over the gate’s rule that it may be no easier to exploit than the model before it.'
							: ''}
						{champion.override.note}
					</p>
				{/if}
				{#if champion.pinned}
					<p class="pinned mt-5 text-paper">
						Still served by the owner’s decision ({champion.pinned.by}): a newer model,
						<code class="text-green-light">{champion.pinned.champion}</code>, has been promoted for
						these tables, but they keep playing this one until the newer model's real-time search
						passes its own gate. The results here are this model's.
					</p>
				{/if}
				{#if !SERVED_SEATS.includes(champion.seats)}
					<p class="not-served mt-5 text-paper">
						Not offered at the tables yet: this model has passed the promotion gate, and serving it
						at {champion.seats}-seat tables is still being built.
					</p>
				{/if}
				<p class="mt-5">{measuredText(champion.seats)}</p>
				{#each champion.evaluations as evaluation (evaluation.report)}
					<h4 class="mt-8 mb-3 text-paper">
						{evaluation.candidate !== 'bundle'
							? 'The trained checkpoint, before rounding'
							: SERVED_SEATS.includes(champion.seats)
								? 'The strategy this site serves'
								: 'The strategy as it will be served'}
					</h4>
					<div class="ui-inset overflow-x-auto">
						<table class="w-full border-collapse text-s ge-600:table-fixed">
							<caption class="sr-only">
								Results of {champion.name}, {evaluation.candidate === 'bundle'
									? 'as served'
									: 'as trained'}
							</caption>
							<thead class="text-gold-light">
								<tr>
									<th scope="col" class={cell}>Against, and stacks</th>
									<th scope="col" class="{wide} {narrow}">Hands</th>
									<th scope="col" class="{number} {middle}">Won per 100</th>
									<th scope="col" class="{interval} {broad}">95% interval</th>
								</tr>
							</thead>
							<tbody>
								{#each evaluation.results as row (`${row.opponent}-${row.stack_bb}`)}
									<tr class={row.gate ? 'text-paper' : ''}>
										<th scope="row" class="{cell} font-[400]">
											{opponentName(row)}{#if row.gate}<span class="text-gold-light">*</span>{/if}
											<span class="block text-haze">{row.stack_bb} bb</span>
										</th>
										<td class={wide}>{row.hands.toLocaleString('en-US')}</td>
										<td class={number}>{winRate(row.bb_per_100)}</td>
										<td class={interval}>{winRate(row.ci95[0])} to {winRate(row.ci95[1])}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
					<p class="mt-3 text-s text-haze">
						<span class="text-gold-light">*</span> The promotion gate: a model is served only if
						each of these intervals is above zero{champion.override
							? `, or by the owner’s decision (${champion.override.by}, above)`
							: ''}. {evaluation.deals.toLocaleString('en-US')} deals a matchup, each played from {champion.seats ===
						2
							? 'both seats'
							: `all ${champion.seats} seats`}
						({(champion.seats * evaluation.deals).toLocaleString('en-US')} hands), seed {evaluation.seed}.
						<a
							class="text-gold-light"
							href="{REPOSITORY}/{evaluation.report}.md"
							rel="noreferrer external"
						>
							The full report
						</a>
						has every input, so anyone can rerun it and get the same numbers.
					</p>
				{/each}

				{#if champion.search}
					{@const search = champion.search}
					<h4 class="mt-8 mb-3 text-paper">With real-time search</h4>
					<p>
						{#if search.level.startsWith('multiway-')}
							At tables of seven to nine RiverMind Hard also runs real-time depth-limited multiway
							search on river subgames and unequal-stack preflop shove spots, falling back to the
							model alone if a decision reaches its 1.5-second limit. This way of playing was
							measured on its own:
						{:else}
							In a heads-up hand RiverMind Hard plays this model until the {search.level.startsWith(
								'flop-search'
							)
								? 'flop'
								: search.level.startsWith('turn-search')
									? 'turn'
									: 'river'}, then works out each decision afresh: it solves the rest of the hand
							for every holding either player could have, given how the hand was played, and plays
							its own share of that solution.{search.level.startsWith('flop-search')
								? search.value_net
									? ' On the flop and turn it looks ahead through learned public-belief-state value networks.'
									: ' On the flop and turn it looks ahead to later streets through the model’s own play.'
								: search.level.startsWith('turn-search')
									? search.value_net
										? ' On the turn it values river leaves through a learned public-belief-state value network trained from converged river solves, and carries its solved turn ranges into the river.'
										: ' On the turn it looks ahead to the river through the model’s own play.'
									: ''}{search.settings?.safety
								? ' Safe subgame solving keeps off-tree play earlier in the hand from trapping it.'
								: ''} A decision that takes longer than two seconds falls back to the model alone. This
							way of playing was measured on its own:
						{/if}
					</p>
					<div class="ui-inset mt-5 overflow-x-auto">
						<table class="w-full border-collapse text-s ge-600:table-fixed">
							<caption class="sr-only">Results of {champion.name} with real-time search</caption>
							<thead class="text-gold-light">
								<tr>
									<th scope="col" class={cell}>Against, and stacks</th>
									<th scope="col" class="{wide} {narrow}">Hands</th>
									<th scope="col" class="{number} {middle}">Won per 100</th>
									<th scope="col" class="{interval} {broad}">95% interval</th>
								</tr>
							</thead>
							<tbody>
								{#each search.evaluation.results as row (`${row.opponent}-${row.stack_bb}`)}
									<tr class={row.gate ? 'text-paper' : ''}>
										<th scope="row" class="{cell} font-[400]">
											{opponentName(row)}{#if row.gate}<span class="text-gold-light">*</span>{/if}
											<span class="block text-haze">{row.stack_bb} bb</span>
										</th>
										<td class={wide}>{row.hands.toLocaleString('en-US')}</td>
										<td class={number}>{winRate(row.bb_per_100)}</td>
										<td class={interval}>{winRate(row.ci95[0])} to {winRate(row.ci95[1])}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
					<p class="mt-3 text-s text-haze">
						<span class="text-gold-light">*</span>
						{#if search.gate}
							{@const ahead = search.gate.results.find((r) => r.opponent === 'blueprint')}
							Search is served because, by the owner’s decision ({search.gate.by}), the gate read
							these matches’ AIVAT intervals, which take the luck of the cards out of the same
							hands, and each is above zero{ahead
								? ` (against the model alone ${winRate(ahead.bb_per_100)}, ${winRate(ahead.ci95[0])} to ${winRate(ahead.ci95[1])}); the plain intervals above are not all above zero`
								: ''}. It must also be no easier to exploit than the model alone: a best response
						{:else}
							Search is served only if each of these intervals is above zero, and if it is no easier
							to exploit than the model alone: a best response
						{/if}
						that looks one decision ahead won at least {search.lbr.lbr_bb_per_100.toFixed(2)} big blinds
						per 100 hands against it ({search.lbr.ci95[0].toFixed(2)} to {search.lbr.ci95[1].toFixed(
							2
						)}), against {search.lbr.blueprint_lbr_bb_per_100.toFixed(2)} for the model alone.
						{search.evaluation.deals.toLocaleString('en-US')} deals a matchup, seed {search
							.evaluation.seed}.
						<a
							class="text-gold-light"
							href="{REPOSITORY}/{search.evaluation.report}.md"
							rel="noreferrer external"
						>
							The full report
						</a>
						and
						<a
							class="text-gold-light"
							href="{REPOSITORY}/{search.lbr.report}.md"
							rel="noreferrer external"
						>
							the exploitability report
						</a>
						have every input.
					</p>
					<h4 class="mt-8 mb-3 text-paper">With safe session adaptation</h4>
					<p>{HARD_ADAPTATION_ABOUT}</p>
					<p class="mt-3 text-s text-haze">
						Measured heads-up on hu-m2-s0-3500m with search against extreme leak probes (+94.7 to
						+534.9 bb/100 gained vs the Shove probe at 40/100/200 bb, +830.4 vs the Calling bot),
						adversarial trap-switchers (no counter-exploitation loss once they turn tight: +0.08,
						−3.96 to +4.13), and balanced blueprints (+0.00 bb/100 drift).
						<a
							class="text-gold-light"
							href="{SOURCE}/{HARD_ADAPTATION_REPORT_PATH}"
							rel="noreferrer external"
						>
							The safe session-adaptation report
						</a>
						has every paired matchup, safety bound and latency measurement.
					</p>
				{/if}

				<h4 class="mt-8 mb-3 text-paper">What these numbers do not say</h4>
				<ul class={list}>
					{#each BOT_CAVEATS as caveat (caveat)}<li>{caveat}</li>{/each}
				</ul>

				<h4 class="mt-8 mb-3 text-paper">What the server checks before it plays</h4>
				<p>
					The table server loads the model only if every file matches the registry, so the strategy
					at your table is the one measured above{champion.medium
						? ', for Hard and for Medium'
						: ''}. {champion.buildsOn ? 'Its early table’s' : 'Its strategy file’s'} SHA-256 is
					<code class="text-s break-all text-green-light">
						{(champion.bundle.files as Record<string, string | undefined>)[
							champion.buildsOn ? 'early.u8' : 'strategy.u8'
						]}
					</code>
					and {champion.buildsOn ? 'the six-seat model’s card tables’' : 'its card tables’'} is
					<code class="text-s break-all text-green-light">
						{champion.bundle.table_set}
					</code>{#if champion.search?.value_net}, and its PBS value network’s is
						<code class="text-s break-all text-green-light">
							{champion.search.value_net.sha256}
						</code>{/if}.
					<a class="text-gold-light" href="{REPOSITORY}/models.md" rel="noreferrer external">
						The model registry
					</a>
					lists every model put to the gate, including those that did not pass.
				</p>
			</section>
			{#if champion.mediumV2 || champion.medium}
				{@const v2 = champion.mediumV2}
				{@const level = champion.medium}
				<section aria-labelledby="medium-{champion.format}">
					<h3 id="medium-{champion.format}" class={heading}>RiverMind Medium, {champion.format}</h3>
					<p>
						RiverMind Medium plays a single coherent intermediate strategy built on
						<code class="text-green-light">{champion.name}</code> with realistic cash-game sizing
						(no deep open-shoves, position- and limper-aware raises, non-all-in 3-bets and 4-bets,
						and stack-aware shove defense), {champion.buildsOn
							? 'and it plays tables of seven to nine seats'
							: SERVED_SEATS.includes(champion.seats)
								? playsWhat(champion.seats, mediumMultiway, mediumNine)
								: `and it plays tables of ${champion.seats} seats only`}.
					</p>
					<p class="mt-5">
						It sits strictly between RiverMind Easy and RiverMind Hard in duplicate matches:
					</p>
					<div class="ui-inset mt-5 overflow-x-auto">
						<table class="w-full border-collapse text-s ge-600:table-fixed">
							<caption class="sr-only">
								Results of RiverMind Medium made from {champion.name}
							</caption>
							<thead class="text-gold-light">
								<tr>
									<th scope="col" class={cell}>Against, and stacks</th>
									<th scope="col" class="{wide} {narrow}">Hands</th>
									<th scope="col" class="{number} {middle}">Won per 100</th>
									<th scope="col" class="{interval} {broad}">95% interval</th>
								</tr>
							</thead>
							<tbody>
								{#each v2 ? v2.results : level!.evaluation.results as row (`${row.opponent}-${row.stack_bb}`)}
									<tr>
										<th scope="row" class="{cell} font-[400]">
											{opponentName(row)}
											<span class="block text-haze">{row.stack_bb} bb</span>
										</th>
										<td class={wide}>{row.hands.toLocaleString('en-US')}</td>
										<td class={number}>{winRate(row.bb_per_100)}</td>
										<td class={interval}>{winRate(row.ci95[0])} to {winRate(row.ci95[1])}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
					<p class="mt-3 text-s text-haze">
						{#if v2}
							{v2.deals.toLocaleString('en-US')} duplicate deals per skill-ladder matchup (seed 20261204);
							also beats the Shove probe at 40, 100 and 200 bb across 2, 6 and 9 seats.
							<a
								class="text-gold-light"
								href="{SOURCE}/{EASY_MEDIUM_REPORT_PATH}"
								rel="noreferrer external"
							>
								The full Easy &amp; Medium report
							</a>
							has every input and sizing audit.
						{:else if level}
							{level.evaluation.deals.toLocaleString('en-US')} deals a matchup, each played from {champion.seats ===
							2
								? 'both seats'
								: `all ${champion.seats} seats against ${champion.seats - 1} copies of its opponent`}
							({(champion.seats * level.evaluation.deals).toLocaleString('en-US')} hands), seed {level
								.evaluation.seed}.
							<a
								class="text-gold-light"
								href="{REPOSITORY}/{level.evaluation.report}.md"
								rel="noreferrer external"
							>
								The full report
							</a>
							has every input.
						{/if}
						What the numbers above say and do not say about Hard holds for Medium too.
					</p>
				</section>
			{/if}
		{:else}
			<section aria-labelledby="hard-none">
				<h3 id="hard-none" class={heading}>Trained bots</h3>
				<p>No trained bot has passed the promotion gate yet.</p>
			</section>
		{/each}

		<section aria-labelledby="lifelike">
			<h3 id="lifelike" class={heading}>RiverMind Lifelike</h3>
			{#each LIFELIKE_ABOUT as paragraph, i (i)}
				<p class={i > 0 ? 'mt-5' : ''}>{paragraph}</p>
			{/each}
			<h4 class="mt-8 mb-3 text-paper">Published evaluation (τ = 0.50, 100 bb)</h4>
			<p>
				Lifelike was measured on the models this site serves, in duplicate matches as RiverMind Hard
				was: every deal is played once from each seat against a table of one opponent, at blinds of
				50 and 100 with 100 big blinds each.
			</p>
			{#each lifelike as format (format.format)}
				<h5 class="mt-6 mb-3 text-paper-shade">
					{format.title}, on <code>{format.model}</code>
				</h5>
				<div class="ui-inset overflow-x-auto" data-lifelike={format.format}>
					<table class="w-full border-collapse text-s ge-600:table-fixed">
						<caption class="sr-only">
							Results of RiverMind Lifelike at τ = 0.50, {format.title}, 100 bb
						</caption>
						<thead class="text-gold-light">
							<tr>
								<th scope="col" class={cell}>Against, and stacks</th>
								<th scope="col" class="{wide} {narrow}">Hands</th>
								<th scope="col" class="{number} {middle}">Won per 100</th>
								<th scope="col" class="{interval} {broad}">95% interval</th>
							</tr>
						</thead>
						<tbody>
							{#each format.rows as row (row.opponent)}
								<tr class={row.opponent === 'heuristic' ? 'text-paper' : ''}>
									<th scope="row" class="{cell} font-[400]">
										{row.name}
										<span class="block text-haze">100 bb</span>
									</th>
									<td class={wide}>{row.hands.toLocaleString('en-US')}</td>
									<td class={number}>{winRate(row.bb_per_100)}</td>
									<td class={interval}>{winRate(row.ci95[0])} to {winRate(row.ci95[1])}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				<p class="mt-3 text-s text-haze">
					{format.deals.toLocaleString('en-US')} deals a matchup, each played from {format.seats ===
					2
						? 'both seats'
						: `all ${format.seats} seats against ${format.seats - 1} copies of its opponent`}
					({(format.deals * format.seats).toLocaleString('en-US')} hands), seed {LIFELIKE_EVAL_SEED}.
				</p>
			{/each}
			<p class="mt-5">
				“RiverMind Hard’s model alone” is the model Lifelike is built on, playing by itself: no
				real-time search and no session reads. The RiverMind Hard you meet heads-up also searches
				the turn and river, and Lifelike played it too, on the same
				{LIFELIKE_VS_SEARCH.deals.toLocaleString('en-US')} deals: it
				{LIFELIKE_VS_SEARCH.bb_per_100 < 0 ? 'lost' : 'won'}
				{Math.abs(LIFELIKE_VS_SEARCH.bb_per_100).toFixed(1)} big blinds per 100 hands (95% interval {winRate(
					LIFELIKE_VS_SEARCH.ci95[0]
				)} to {winRate(LIFELIKE_VS_SEARCH.ci95[1])}){#if searchEven}. That interval holds zero, so
					the match does not show either bot to be the stronger heads-up{/if}. Hard searched with no
				time limit there, as in its own evaluation, and Lifelike played without its session reads.
				At seven- to nine-seat tables Hard searches too, and that Hard was not the opponent here.
			</p>
			<p class="mt-5">
				These numbers, like the others on this page, say how it does against these bots and nothing
				about how it does against you.
			</p>
			<p class="mt-5">
				With its session reads on, heads-up against the Shove probe, it won
				{winRate(LIFELIKE_SESSION_READS.bb_per_100)} big blinds per 100 hands over
				{LIFELIKE_SESSION_READS.hands.toLocaleString('en-US')} hands (95% interval
				{winRate(LIFELIKE_SESSION_READS.ci95[0])} to {winRate(LIFELIKE_SESSION_READS.ci95[1])}).
			</p>
			<p class="mt-3 text-s text-haze">
				On held-out human decisions ({LIFELIKE_HUMAN_LIKENESS.decisions.toLocaleString('en-US')}
				decisions by {LIFELIKE_HUMAN_LIKENESS.players} players no prior saw), τ = 0.50 cuts the negative
				log-likelihood by {lifelikeNllCut().toFixed(1)}% against the blueprints alone ({LIFELIKE_HUMAN_LIKENESS.blueprint_nll.toFixed(
					2
				)} → {LIFELIKE_HUMAN_LIKENESS.nll.toFixed(2)} nats) and names the action the person took {LIFELIKE_HUMAN_LIKENESS.top1_pct.toFixed(
					1
				)}% of the time, with no deep open-shoves at 2, 6 or 9 seats and no loss in the second phase
				of the trap-switcher test.
				<a class="text-gold-light" href="{SOURCE}/{LIFELIKE_REPORT_PATH}" rel="noreferrer external">
					The full Lifelike report
				</a>
				and
				<a
					class="text-gold-light"
					href="{REPOSITORY}/evaluations/phh-human-prior.md"
					rel="noreferrer external"
				>
					the PHH human-prior report
				</a>
				record every seed and command.
			</p>
		</section>
		<ContentLinks />
		<div class="mt-5"><PolicyLinks inline /></div>
	</article>
</main>
