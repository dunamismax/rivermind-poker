<script lang="ts">
	// The table's settings away from a table (P6.5): the same panel as the table's bar
	// opens, with voice's settings as this browser keeps them for the next table.
	import { resolve } from '$app/paths';
	import SiteHeader from '#lib/components/SiteHeader.svelte';
	import { StoredVoice } from '#lib/nl/preferences.svelte.ts';
	import PushSettings from '#lib/nl/PushSettings.svelte';
	import SettingsPanel from '#lib/nl/SettingsPanel.svelte';

	const voice = new StoredVoice();
</script>

<svelte:head>
	<title>Settings · RiverMind Poker</title>
	<meta name="robots" content="noindex" />
</svelte:head>

<SiteHeader>
	<a class="ui-btn small" href={resolve('/')}>Play</a>
</SiteHeader>

<main class="page mx-auto max-w-[860px] p-8 lt-600:p-4">
	<article class="ui-panel grid gap-6 px-10 pt-8 pb-10 lt-600:px-6">
		<h2 class="text-l text-gold text-shadow-ink">Settings</h2>
		<p class="text-s text-paper-shade">
			They stay in this browser and change every table you play here. Nothing is sent anywhere.
			Notifications, below, are the one exception, and only if you turn them on.
		</p>
		<SettingsPanel {voice} />
	</article>
	<article class="ui-panel mt-8 grid gap-6 px-10 pt-8 pb-10 lt-600:px-6">
		<PushSettings />
	</article>
</main>
