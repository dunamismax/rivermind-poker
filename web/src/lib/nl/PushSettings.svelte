<script lang="ts">
	// Push notifications (P11.5): turned on per browser, and which ones the player wants.
	import { onMount } from 'svelte';
	import {
		ApiError,
		fetchPush,
		setPushPreferences,
		startSession,
		type ExtendedPushConfigResponse,
		type ExtendedPushPreferences
	} from './api.ts';
	import {
		currentSubscription,
		PUSH_NOTE,
		PUSH_OFF_HERE,
		PUSH_UNSUPPORTED,
		pushSupported,
		turnOff,
		turnOn
	} from './push.ts';

	let config = $state<ExtendedPushConfigResponse | null>(null);
	let supported = $state(true);
	let here = $state(false);
	let busy = $state(false);
	let error = $state('');

	/** What the server offers; a first visit has no session yet, so it makes one. */
	async function load(): Promise<ExtendedPushConfigResponse> {
		try {
			return await fetchPush();
		} catch (e) {
			if (!(e instanceof ApiError) || e.status !== 401) throw e;
			await startSession();
			return fetchPush();
		}
	}

	onMount(() => {
		supported = pushSupported();
		void (async () => {
			try {
				config = await load();
				here = (await currentSubscription()) !== null;
			} catch (e) {
				error = e instanceof Error ? e.message : String(e);
			}
		})();
	});

	async function act(task: () => Promise<void>): Promise<void> {
		busy = true;
		error = '';
		try {
			await task();
			config = await fetchPush();
			here = (await currentSubscription()) !== null;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	type PushToggleKey = keyof ExtendedPushPreferences;

	function choose(key: PushToggleKey, on: boolean): void {
		if (!config) return;
		const next: ExtendedPushPreferences = {
			turn: config.preferences.turn,
			friends: config.preferences.friends,
			invites: config.preferences.invites,
			club: Boolean(config.preferences.club),
			tournament: Boolean(config.preferences.tournament),
			waitlist: Boolean(config.preferences.waitlist),
			[key]: on
		};
		void act(async () => {
			await setPushPreferences(next);
		});
	}

	const CHOICES: [PushToggleKey, string][] = [
		['turn', 'My turn is about to run out while I am away'],
		['friends', 'Someone asks to be my friend'],
		['invites', 'A friend invites me to a table'],
		['club', 'A member opens a game in one of my clubs'],
		['tournament', 'A scheduled tournament starts in 5 minutes or moves my table'],
		['waitlist', 'A waitlisted seat opens for me']
	];
</script>

<section class="push grid gap-4" aria-labelledby="push-title">
	<h3 id="push-title" class="text-m text-gold text-shadow-ink">Notifications</h3>
	<p class="text-s text-paper-shade">{PUSH_NOTE}</p>
	{#if !supported}
		<p class="text-s text-haze">{PUSH_UNSUPPORTED}</p>
	{:else if config && config.web_key === null}
		<p class="text-s text-haze">{PUSH_OFF_HERE}</p>
	{:else if config}
		<div class="flex flex-wrap gap-3">
			{#if here}
				<button
					type="button"
					class="ui-btn small push-off"
					disabled={busy}
					onclick={() => act(turnOff)}
				>
					Turn off in this browser
				</button>
			{:else}
				<button
					type="button"
					class="ui-btn small amber push-on"
					disabled={busy}
					onclick={() => act(() => turnOn(config!.web_key!, import.meta.env.DEV))}
				>
					Turn on in this browser
				</button>
			{/if}
		</div>
		{#if config.subscriptions > 0}
			<fieldset class="grid gap-3" disabled={busy}>
				<legend class="sr-only">Which notifications</legend>
				{#each CHOICES as [key, label] (key)}
					<label class="flex cursor-pointer items-center gap-4 text-paper-shade">
						<input
							type="checkbox"
							class="size-8 accent-gold"
							checked={Boolean(config.preferences[key])}
							onchange={(e) => choose(key, e.currentTarget.checked)}
						/>
						<span>{label}</span>
					</label>
				{/each}
			</fieldset>
		{/if}
	{/if}
	{#if error}<p class="error text-red-light" role="alert">{error}</p>{/if}
</section>
