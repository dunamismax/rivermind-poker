<script lang="ts">
	// The learning pages and the way back to the lobby (P6.7), at the foot of every content
	// page: plain links, so a crawler and a reader can walk the site from any of them.
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { LEARN_LINKS } from '../nl/pages.ts';
</script>

<nav
	class="learn-links mt-14 flex flex-wrap items-center gap-x-6 gap-y-3 border-t-2 border-deep-slate pt-6"
	aria-label="Learn"
>
	<a class="ui-btn small amber" href={resolve('/')}>Play now</a>
	{#each LEARN_LINKS as link (link.path)}
		<a
			class="text-gold-light underline-offset-4 hover:underline"
			href={resolve(link.path)}
			aria-current={page.url.pathname === link.path ? 'page' : undefined}
		>
			{link.link}
		</a>
	{/each}
</nav>
