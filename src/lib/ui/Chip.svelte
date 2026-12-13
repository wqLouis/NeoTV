<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		children,
		selected = false,
		onclick,
		size = 'sm',
		class: className = ''
	}: {
		children: Snippet;
		selected?: boolean;
		onclick?: () => void;
		/** `md` is the touch size used in filter sheets. */
		size?: 'sm' | 'md';
		class?: string;
	} = $props();
</script>

<button
	type="button"
	aria-pressed={selected}
	{onclick}
	class="press relative inline-flex shrink-0 items-center gap-1 rounded-full border font-medium transition-colors
		{size === 'md'
		? 'h-9 px-3.5 text-[12.5px] pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:-inset-y-1 pointer-coarse:after:rounded-full pointer-coarse:after:content-[""]'
		: 'h-7 px-3 text-[11px] pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:-inset-y-2 pointer-coarse:after:rounded-full pointer-coarse:after:content-[""]'}
		{selected
		? 'border-transparent bg-label text-bg'
		: 'border-sep bg-fill/60 text-label-2 hover:bg-fill hover:text-label'} {className}"
>
	{@render children()}
</button>
