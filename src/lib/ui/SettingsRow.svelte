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

<!--
	One row, two columns: the text takes what the control leaves. The description
	wraps to two lines and stops — it never squeezes the label into a sliver, and
	it never pushes the control onto a line of its own, which is what made a
	phone read as a stack of half-empty rows.
-->
<div class="flex min-h-[44px] items-center gap-x-4 px-4 py-2.5 {className}">
	<div class="min-w-0 flex-1">
		<p class="text-[13px] text-label">{label}</p>
		{#if description}
			<p class="mt-0.5 line-clamp-2 text-[11px] leading-snug text-label-3 sm:line-clamp-1">
				{description}
			</p>
		{/if}
	</div>
	{#if trailing}
		<div class="ml-auto shrink-0">{@render trailing()}</div>
	{/if}
</div>
