<script lang="ts">
	// The privacy policy, the terms and support (P5D.15), linked from the lobby and the
	// foot of every content page.
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { POLICY_PAGES } from '#lib/nl/policies.ts';

	let { inline = false }: { inline?: boolean } = $props();
</script>

<nav
	class={[
		'policies flex flex-wrap gap-x-6 gap-y-2 text-s',
		!inline && 'mt-14 border-t-2 border-deep-slate pt-6'
	]}
	aria-label="Privacy, terms and support"
>
	{#each POLICY_PAGES as link (link.path)}
		<a
			class="text-haze underline-offset-4 hover:text-paper hover:underline"
			href={resolve(link.path)}
			aria-current={page.url.pathname === link.path ? 'page' : undefined}
		>
			{link.title}
		</a>
	{/each}
</nav>
