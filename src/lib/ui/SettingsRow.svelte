<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		label,
		description,
		trailing,
		class: className = ''
	}: {
		label: string;
		description?: string;
		trailing?: Snippet;
		class?: string;
	} = $props();
</script>

<div class="flex min-h-[44px] items-center gap-4 px-4 py-2.5 {className}">
	<div class="min-w-0 flex-1">
		<p class="text-[13px] text-label">{label}</p>
		{#if description}
			<p class="mt-0.5 truncate text-[11px] leading-snug text-label-3">{description}</p>
		{/if}
	</div>
	{#if trailing}
		<div class="shrink-0">{@render trailing()}</div>
	{/if}
</div>
