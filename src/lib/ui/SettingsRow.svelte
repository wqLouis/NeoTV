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
	The control keeps the right edge while the text has room. A row with a
	description reserves 10rem for it; a row whose control would eat into that
	reserve drops the control to its own line, right-aligned, so a narrow phone
	wraps the description instead of squeezing it into a sliver. A row without a
	description has nothing to protect and stays on one line.
-->
<div class="flex min-h-[44px] flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5 {className}">
	<div class="{description ? 'min-w-[10rem]' : 'min-w-0'} flex-1">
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
