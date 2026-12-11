<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';

	onMount(() => {
		goto(resolve('/library?tab=history'), { replaceState: true });
	});
</script>

<p class="px-6 py-10 text-subhead text-label-2">正在打开观看记录…</p>
