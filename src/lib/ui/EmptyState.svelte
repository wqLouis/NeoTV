<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { MenuIcon } from './menu-types';

	let {
		icon: Icon,
		title,
		description,
		action
	}: {
		icon?: MenuIcon;
		title: string;
		description?: string;
		action?: Snippet;
	} = $props();
</script>

<div class="flex flex-col items-center justify-center px-6 py-16 text-center">
	{#if Icon}
		<div class="mb-3 grid size-12 place-items-center rounded-full bg-fill-2 text-label-2">
			<Icon size={22} aria-hidden="true" />
		</div>
	{/if}
	<h2 class="text-headline text-label">{title}</h2>
	{#if description}
		<p class="mt-1 max-w-xs text-[12px] leading-relaxed text-label-2">{description}</p>
	{/if}
	{#if action}
		<div class="mt-4">{@render action()}</div>
	{/if}
</div>
