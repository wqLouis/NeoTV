<script lang="ts">
	import CachedImage from '#lib/components/CachedImage.svelte';
	import Menu from './Menu.svelte';
	import type { MenuItem } from './menu-types';

	let {
		title,
		art,
		rating = '',
		year = '',
		genre = '',
		meta = '',
		sub = '',
		onclick,
		contextItems = [],
		class: className = ''
	}: {
		title: string;
		art: string;
		/** Douban score; shown as a badge on the art so the caption stays free. */
		rating?: string;
		year?: string;
		genre?: string;
		/** Fallback caption when no year/genre is known. */
		meta?: string;
		/** Second caption line, e.g. "导演 文牧野". */
		sub?: string;
		onclick?: () => void;
		contextItems?: MenuItem[];
		class?: string;
	} = $props();

	const caption = $derived([year, genre].filter((part) => part.length > 0).join(' · ') || meta);
	const label = $derived(
		[title, rating && `豆瓣 ${rating} 分`, caption, sub].filter(Boolean).join('，')
	);

	let menuOpen = $state(false);
	let menuX = $state(0);
	let menuY = $state(0);

	function openContextMenu(event: MouseEvent) {
		if (contextItems.length === 0) return;
		event.preventDefault();
		menuX = event.clientX;
		menuY = event.clientY;
		menuOpen = true;
	}
</script>

<button
	type="button"
	{onclick}
	oncontextmenu={openContextMenu}
	class="group/card flex w-full flex-col gap-1.5 text-left outline-none {className}"
	aria-label={label}
	aria-haspopup={contextItems.length > 0 ? 'menu' : undefined}
>
	<div
		class="relative aspect-2/3 w-full overflow-hidden rounded-[12px] bg-fill shadow-card transition-[translate,box-shadow] duration-(--dur-2) ease-(--ease-standard) group-focus-visible/card:outline-2 group-focus-visible/card:outline-offset-2 group-focus-visible/card:outline-accent [@media(hover:hover)]:group-hover/card:-translate-y-0.5 [@media(hover:hover)]:group-hover/card:shadow-float"
	>
		<CachedImage
			src={art}
			alt={title}
			referer="https://movie.douban.com/"
			class="size-full object-cover"
		/>
		<span aria-hidden="true" class="absolute inset-0 rounded-[12px] ring-1 ring-white/8 ring-inset"
		></span>
		{#if rating}
			<span
				class="tnum absolute top-1.5 right-1.5 rounded-[6px] bg-black/55 px-1.5 py-0.5 text-[11px] leading-none font-semibold text-white backdrop-blur-[6px]"
			>
				{rating}
			</span>
		{/if}
	</div>
	<div class="min-w-0 px-px">
		<p class="truncate text-[12.5px] leading-[1.3] font-medium text-label">{title}</p>
		{#if caption}
			<p class="mt-0.5 truncate text-[11px] leading-[1.3] text-label-2">{caption}</p>
		{/if}
		{#if sub}
			<p class="truncate text-[10.5px] leading-[1.35] text-label-3">{sub}</p>
		{/if}
	</div>
</button>

<Menu bind:open={menuOpen} x={menuX} y={menuY} items={contextItems} />
