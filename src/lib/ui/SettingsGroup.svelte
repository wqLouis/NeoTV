<script lang="ts">
	import type { Snippet } from 'svelte';

	let { title, children }: { title: string; children: Snippet } = $props();
</script>

<section class="mb-5">
	<h2 class="mb-1.5 px-1 text-[11px] font-semibold text-label-3">{title}</h2>
	<div
		class="divide-y divide-sep/60 overflow-hidden rounded-[16px] border border-sep/60 bg-elev/40"
	>
		{@render children()}
	</div>
</section>
