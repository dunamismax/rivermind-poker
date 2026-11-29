<script lang="ts">
	// A public page's title, description, canonical address and social card (P6.7), from
	// its entry in pages.ts, so the page, the sitemap and the lobby's server-written head
	// all say the same.
	import { fullTitle, headTags, publicPage, type PublicPath } from '../nl/pages.ts';

	let { path }: { path: PublicPath } = $props();
	const page = $derived(publicPage(path));
	const tags = $derived(headTags(page));
</script>

<svelte:head>
	<title>{fullTitle(page)}</title>
	{#each tags as tag, i (i)}
		{#if tag.kind === 'canonical'}
			<link rel="canonical" href={tag.href} />
		{:else if tag.kind === 'name'}
			<meta name={tag.key} content={tag.content} />
		{:else}
			<meta property={tag.key} content={tag.content} />
		{/if}
	{/each}
</svelte:head>
