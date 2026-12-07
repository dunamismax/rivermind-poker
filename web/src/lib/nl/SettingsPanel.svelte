<script lang="ts">
	// The table's settings (P6.5, expanded in P13.2): card back, four-colour vs two-colour
	// deck, clean-2D felt palette, selectable hand-drawn avatar, speed, sounds with volume,
	// keyboard shortcuts, showdown mucking, and voice's settings beside them.
	import { CARD_BACKS } from '../card-assets.ts';
	import { PERSON_AVATARS } from './faces.ts';
	import {
		AUTO_MUCK_HINT,
		BACK_TEXT,
		DECK_COLORS,
		DECK_TEXT,
		DEFAULT_POSTFLOP_PRESETS,
		DEFAULT_PREFLOP_PRESETS,
		DISPLAY_BB_HINT,
		FELTS,
		FELT_TEXT,
		SPEEDS,
		SPEED_HINT,
		SPEED_TEXT,
		normalizePostflopPresets,
		normalizePreflopPresets
	} from './preferences.ts';
	import { preferences } from './preferences.svelte.ts';
	import { SHORTCUTS } from './shortcuts.ts';
	import { play } from './sounds.ts';
	import TableCard from './TableCard.svelte';
	import VoiceSettingsFields, { type VoiceSettingsHost } from './VoiceSettingsFields.svelte';

	let { voice }: { voice: VoiceSettingsHost } = $props();

	const heading = 'text-m text-gold-light';
	const box = 'size-10 accent-gold';
	const avatarIndices = Array.from({ length: PERSON_AVATARS }, (_, i) => i);
	const volumePercent = $derived(Math.round(preferences.soundVolume * 100));

	function updatePreflopPreset(index: number, raw: string) {
		const value = Number(raw);
		if (!Number.isFinite(value)) return;
		const next = [...preferences.preflopPresets];
		next[index] = value;
		preferences.set('preflopPresets', normalizePreflopPresets(next));
	}

	function updatePostflopPreset(index: number, raw: string) {
		const value = Number(raw);
		if (!Number.isFinite(value)) return;
		const next = [...preferences.postflopPresets];
		next[index] = value;
		preferences.set('postflopPresets', normalizePostflopPresets(next));
	}

	function resetBetPresets() {
		preferences.set('preflopPresets', [...DEFAULT_PREFLOP_PRESETS]);
		preferences.set('postflopPresets', [...DEFAULT_POSTFLOP_PRESETS]);
	}
</script>

<div class="settings-panel grid gap-8 text-s text-mist">
	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Card back</legend>
		<div class="backs flex flex-wrap gap-6">
			{#each CARD_BACKS as back (back)}
				<label class="flex cursor-pointer items-center gap-3">
					<input
						type="radio"
						class={box}
						name="card-back"
						value={back}
						checked={preferences.back === back}
						onchange={() => preferences.set('back', back)}
					/>
					<span class="[--k:0.42]" aria-hidden="true"><TableCard card={null} {back} /></span>
					{BACK_TEXT[back]}
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">Face-down cards show this back.</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Deck colours</legend>
		<div class="decks flex flex-wrap gap-6">
			{#each DECK_COLORS as deck (deck)}
				<label class="flex cursor-pointer items-center gap-3">
					<input
						type="radio"
						class={box}
						name="deck-colors"
						value={deck}
						checked={preferences.deck === deck}
						onchange={() => preferences.set('deck', deck)}
					/>
					<span class="flex gap-1 [--k:0.36]" aria-hidden="true">
						<TableCard card={{ rank: 14, suit: 'diamonds' }} {deck} />
						<TableCard card={{ rank: 14, suit: 'clubs' }} {deck} />
					</span>
					{DECK_TEXT[deck]}
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">
			Four-colour gives diamonds blue and clubs green for quick flush reading. Two-colour uses
			classic red and black.
		</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Table felt</legend>
		<div class="felts flex flex-wrap gap-x-6 gap-y-3">
			{#each FELTS as felt (felt)}
				<label class="flex cursor-pointer items-center gap-3">
					<input
						type="radio"
						class={box}
						name="table-felt"
						value={felt}
						checked={preferences.felt === felt}
						onchange={() => preferences.set('felt', felt)}
					/>
					<span class="felt-swatch felt-swatch-{felt}" aria-hidden="true"></span>
					{FELT_TEXT[felt]}
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">Changes the felt colour across every table you play.</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Avatar</legend>
		<div class="avatars flex flex-wrap items-center gap-x-5 gap-y-3">
			<label class="flex cursor-pointer items-center gap-3">
				<input
					type="radio"
					class={box}
					name="player-avatar"
					value="auto"
					checked={preferences.avatar === null}
					onchange={() => preferences.set('avatar', null)}
				/>
				Auto
			</label>
			{#each avatarIndices as index (index)}
				<label class="flex cursor-pointer items-center gap-2">
					<input
						type="radio"
						class={box}
						name="player-avatar"
						value={String(index)}
						checked={preferences.avatar === index}
						onchange={() => preferences.set('avatar', index)}
					/>
					<span class="sprite avatar avatar-person-{index}" aria-hidden="true"></span>
					<span class="sr-only">Avatar {index + 1}</span>
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">
			Pick a hand-drawn avatar for your seat plate, or leave on Auto to match your name.
		</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Speed</legend>
		<div class="flex flex-wrap gap-6">
			{#each SPEEDS as speed (speed)}
				<label class="flex cursor-pointer items-center gap-3">
					<input
						type="radio"
						class={box}
						name="speed"
						value={speed}
						checked={preferences.speed === speed}
						onchange={() => preferences.set('speed', speed)}
					/>
					{SPEED_TEXT[speed]}
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">
			{SPEED_HINT}{#if preferences.reduced}&#32;This device asks for reduced motion, so the table
				stays still whatever is chosen here.{/if}
		</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Sounds</legend>
		<div class="flex flex-wrap items-center gap-6">
			<label class="flex items-center gap-3">
				<input
					type="checkbox"
					class={box}
					checked={preferences.sound}
					onchange={(e) => preferences.set('sound', e.currentTarget.checked)}
				/>
				Sounds
			</label>
			<button
				type="button"
				class="ui-btn small"
				disabled={!preferences.sound}
				onclick={() => play('turn', preferences.sound, preferences.soundVolume)}
			>
				Play the turn sound
			</button>
		</div>
		<label class="flex min-w-0 flex-wrap items-center gap-3">
			<span>Sound volume</span>
			<input
				type="range"
				class="ui-range min-w-0 max-w-[220px] flex-1"
				min="0"
				max="100"
				step="5"
				disabled={!preferences.sound}
				value={volumePercent}
				aria-valuetext="{volumePercent}%"
				oninput={(e) => preferences.set('soundVolume', Number(e.currentTarget.value) / 100)}
			/>
			<span class="w-18 text-right text-paper">{volumePercent}%</span>
		</label>
		<p class="text-paper-shade">
			Table cues for your turn, deals, actions, low clock, won pots and blind levels. Turning Sounds
			off mutes them all.
		</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Keyboard</legend>
		<label class="flex items-center gap-3">
			<input
				type="checkbox"
				class={box}
				checked={preferences.shortcuts}
				onchange={(e) => preferences.set('shortcuts', e.currentTarget.checked)}
			/>
			Keyboard shortcuts
		</label>
		<dl
			class={[
				'shortcuts grid grid-cols-[auto_1fr] gap-x-6 gap-y-2',
				!preferences.shortcuts && 'opacity-60'
			]}
		>
			{#each SHORTCUTS as shortcut (shortcut.keys)}
				<dt><kbd class="ui-inset px-2 py-0 font-mono text-paper">{shortcut.keys}</kbd></dt>
				<dd>{shortcut.text}</dd>
			{/each}
		</dl>
		<p class="text-paper-shade">
			The table's keys work on your turn; voice's while you are in voice. None of them acts while
			you type in a field.
		</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Display &amp; bet sizing</legend>
		<label class="flex cursor-pointer items-center gap-3">
			<input
				type="checkbox"
				class={box}
				checked={preferences.displayInBb}
				onchange={(e) => preferences.set('displayInBb', e.currentTarget.checked)}
			/>
			Show amounts in big blinds (BB)
		</label>
		<p class="text-paper-shade">{DISPLAY_BB_HINT}</p>
		<div class="grid gap-2 pt-1">
			<span class="text-paper">Preflop open presets (BB)</span>
			<div class="flex flex-wrap items-center gap-2">
				{#each preferences.preflopPresets as value, i (i)}
					<label class="flex items-center gap-1">
						<span class="sr-only">Preflop preset {i + 1} in big blinds</span>
						<input
							type="number"
							class="ui-field w-34 text-right"
							min="2"
							max="25"
							step="0.5"
							{value}
							onchange={(e) => updatePreflopPreset(i, e.currentTarget.value)}
						/>
						<span class="text-paper-shade">×</span>
					</label>
				{/each}
			</div>
		</div>
		<div class="grid gap-2">
			<span class="text-paper">Postflop presets (% pot)</span>
			<div class="flex flex-wrap items-center gap-2">
				{#each preferences.postflopPresets as value, i (i)}
					<label class="flex items-center gap-1">
						<span class="sr-only">Postflop preset {i + 1} in percent of pot</span>
						<input
							type="number"
							class="ui-field w-34 text-right"
							min="10"
							max="500"
							step="5"
							{value}
							onchange={(e) => updatePostflopPreset(i, e.currentTarget.value)}
						/>
						<span class="text-paper-shade">%</span>
					</label>
				{/each}
			</div>
		</div>
		<div>
			<button type="button" class="ui-btn small" onclick={resetBetPresets}>Reset presets</button>
		</div>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Showdown</legend>
		<label class="flex cursor-pointer items-center gap-3">
			<input
				type="checkbox"
				class={box}
				checked={preferences.autoMuckLosing}
				onchange={(e) => preferences.set('autoMuckLosing', e.currentTarget.checked)}
			/>
			Auto-muck losing hands
		</label>
		<p class="text-paper-shade">{AUTO_MUCK_HINT}</p>
	</fieldset>

	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Table voice</legend>
		<VoiceSettingsFields {voice} keys={false} />
	</fieldset>
</div>
