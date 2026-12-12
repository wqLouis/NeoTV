<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { onMount } from 'svelte';

	/*
	 * 下载 is the third tab of 片库, not a destination of its own. This page only
	 * exists so a `/downloads` URL saved from an earlier build lands on the real
	 * surface instead of a 404; it renders nothing.
	 */
	onMount(() => {
		void goto(resolve('/library?tab=downloads'), { replaceState: true });
	});
</script>
