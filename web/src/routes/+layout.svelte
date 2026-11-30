<script lang="ts">
	import '../app.css';
	import { onMount } from 'svelte';
	import { preferences } from '#lib/nl/preferences.svelte.ts';
	import { prepareSounds } from '#lib/nl/sounds.ts';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();

	// The guest's table settings (P6.5) and the table's sounds, once the page is up.
	onMount(() => {
		preferences.start();
		prepareSounds();
	});
</script>

{@render children()}
