<script lang="ts">
	// The table's settings (P6.5): the card back, the speed of the table, its sounds and
	// their mute, the keys, and voice's settings beside them. On /settings and in the
	// table's bar; they keep in this browser (`preferences.svelte.ts`).
	import { CARD_BACKS } from '../card-assets.ts';
	import PlayingCard from '../components/PlayingCard.svelte';
	import {
		BACK_TEXT,
		SPEEDS,
		SPEED_HINT,
		SPEED_TEXT,
		TABLE_MODES,
		TABLE_MODE_HINT,
		TABLE_MODE_TEXT
	} from './preferences.ts';
	import { preferences } from './preferences.svelte.ts';
	import { SHORTCUTS } from './shortcuts.ts';
	import { play } from './sounds.ts';
	import VoiceSettingsFields, { type VoiceSettingsHost } from './VoiceSettingsFields.svelte';

	let { voice }: { voice: VoiceSettingsHost } = $props();

	const heading = 'text-m text-gold-light';
	const box = 'size-10 accent-gold';
</script>

<div class="settings-panel grid gap-8 text-s text-mist">
	<fieldset class="grid gap-3">
		<legend class="{heading} mb-3">Table view</legend>
		<div class="flex flex-wrap gap-6">
			{#each TABLE_MODES as mode (mode)}
				<label class="flex cursor-pointer items-center gap-3">
					<input
						type="radio"
						class={box}
						name="table-mode"
						value={mode}
						checked={preferences.tableMode === mode}
						onchange={() => preferences.set('tableMode', mode)}
					/>
					{TABLE_MODE_TEXT[mode]}
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">{TABLE_MODE_HINT}</p>
	</fieldset>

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
					<span class="[--k:0.42]" aria-hidden="true"><PlayingCard card={null} {back} /></span>
					{BACK_TEXT[back]}
				</label>
			{/each}
		</div>
		<p class="text-paper-shade">
			Face-down cards show this back. The faces are always four-colour.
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
				onclick={() => play('turn', preferences.sound)}
			>
				Play the turn sound
			</button>
		</div>
		<p class="text-paper-shade">
			A chime when your turn comes and another when you win a pot. Turning Sounds off mutes them.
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
		<legend class="{heading} mb-3">Table voice</legend>
		<VoiceSettingsFields {voice} keys={false} />
	</fieldset>
</div>
