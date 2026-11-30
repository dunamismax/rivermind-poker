<script lang="ts">
	// Voice's settings (P4C.6), in voice's panel at a table and in the settings (P6.5),
	// where `voice` may be the stored settings alone: then the devices, which need the
	// microphone's permission, are left to the panel.
	import { BITRATES, type Bitrate, type VoiceSettings } from '../voice/settings.ts';
	import { BITRATE_TEXT } from './voice-words.ts';

	export type VoiceSettingsHost = {
		settings: VoiceSettings;
		set<K extends keyof VoiceSettings>(name: K, value: VoiceSettings[K]): void;
		inputs?: { id: string; label: string }[];
		outputs?: { id: string; label: string }[];
		canChooseOutput?: boolean;
		denoiseProblem?: string | null;
	};

	let { voice, keys = true }: { voice: VoiceSettingsHost; keys?: boolean } = $props();

	function select(event: Event): string | null {
		const value = (event.currentTarget as HTMLSelectElement).value;
		return value === '' ? null : value;
	}
</script>

<div class="grid gap-3">
	<label class="flex items-center gap-3">
		<input
			type="checkbox"
			class="size-10 accent-gold"
			checked={voice.settings.pushToTalk}
			onchange={(e) => voice.set('pushToTalk', e.currentTarget.checked)}
		/>
		Push to talk (hold V, or hold the talk button)
	</label>
	{#if voice.inputs?.length}
		<label class="grid gap-1">
			Microphone
			<select
				class="ui-field"
				value={voice.settings.input ?? ''}
				onchange={(e) => voice.set('input', select(e))}
			>
				<option value="">The browser's default</option>
				{#each voice.inputs ?? [] as input (input.id)}
					<option value={input.id}>{input.label}</option>
				{/each}
			</select>
		</label>
	{/if}
	{#if voice.canChooseOutput && voice.outputs?.length}
		<label class="grid gap-1">
			Speakers
			<select
				class="ui-field"
				value={voice.settings.output ?? ''}
				onchange={(e) => voice.set('output', select(e))}
			>
				<option value="">The browser's default</option>
				{#each voice.outputs ?? [] as output (output.id)}
					<option value={output.id}>{output.label}</option>
				{/each}
			</select>
		</label>
	{/if}
	<fieldset class="grid gap-2">
		<legend class="mb-1">The microphone's processing</legend>
		<label class="flex items-center gap-3">
			<input
				type="checkbox"
				class="size-10 accent-gold"
				checked={voice.settings.echoCancellation}
				onchange={(e) => voice.set('echoCancellation', e.currentTarget.checked)}
			/>
			Echo cancellation
		</label>
		<label class="flex items-center gap-3">
			<input
				type="checkbox"
				class="size-10 accent-gold"
				checked={voice.settings.noiseSuppression}
				onchange={(e) => voice.set('noiseSuppression', e.currentTarget.checked)}
			/>
			Noise suppression
		</label>
		<label class="flex items-center gap-3">
			<input
				type="checkbox"
				class="size-10 accent-gold"
				checked={voice.settings.autoGainControl}
				onchange={(e) => voice.set('autoGainControl', e.currentTarget.checked)}
			/>
			Automatic gain
		</label>
		<label class="flex items-center gap-3">
			<input
				type="checkbox"
				class="size-10 accent-gold"
				checked={voice.settings.denoise}
				onchange={(e) => voice.set('denoise', e.currentTarget.checked)}
			/>
			Stronger noise suppression (RNNoise)
		</label>
		{#if voice.settings.denoise && voice.denoiseProblem}
			<p class="text-paper-shade" role="status">{voice.denoiseProblem}</p>
		{/if}
	</fieldset>
	<label class="grid gap-1">
		Quality
		<select
			class="ui-field"
			value={voice.settings.bitrate}
			onchange={(e) => voice.set('bitrate', Number(e.currentTarget.value) as Bitrate)}
		>
			{#each BITRATES as rate (rate)}
				<option value={rate}>{BITRATE_TEXT[rate]}</option>
			{/each}
		</select>
	</label>
	<label class="flex items-center gap-3">
		<input
			type="checkbox"
			class="size-10 accent-gold"
			checked={voice.settings.spatial}
			onchange={(e) => voice.set('spatial', e.currentTarget.checked)}
		/>
		Each voice from its seat's side of the table
	</label>
	<label class="flex items-center gap-3">
		<input
			type="checkbox"
			class="size-10 accent-gold"
			checked={voice.settings.ask}
			onchange={(e) => voice.set('ask', e.currentTarget.checked)}
		/>
		Ask before joining voice at each table
	</label>
	<p class="text-paper-shade">
		{#if keys}Keys: M mutes you, D deafens you{voice.settings.pushToTalk
				? ', and holding V talks'
				: ''}.&#32;{/if}Each player's mute and volume are on their seat's menu.
	</p>
</div>
