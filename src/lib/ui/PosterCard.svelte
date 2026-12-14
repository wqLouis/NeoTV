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
		/** Extra caption, e.g. "导演 文牧野"; joins the meta line. */
		sub?: string;
		onclick?: () => void;
		contextItems?: MenuItem[];
		class?: string;
	} = $props();

	/* One caption line: whatever the poster cannot say by itself. */
	const caption = $derived(
		[[year, genre].filter((part) => part.length > 0).join(' · ') || meta, sub]
			.filter((part) => part.length > 0)
			.join(' · ')
	);
	const label = $derived(
		[title, rating && `豆瓣 ${rating} 分`, caption].filter(Boolean).join('，')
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
	class="press group/card flex w-full flex-col gap-1.5 text-left outline-none {className}"
	aria-label={label}
	aria-haspopup={contextItems.length > 0 ? 'menu' : undefined}
>
	<!-- Borderless: the artwork is the card, with a subtle neutral edge outline. -->
	<div
		class="relative aspect-2/3 w-full overflow-hidden rounded-tile outline-1 -outline-offset-1 outline-black/10 transition-[translate,box-shadow] duration-(--dur-2) ease-(--ease-standard) group-focus-visible/card:outline-2 group-focus-visible/card:outline-offset-2 group-focus-visible/card:outline-accent dark:outline-white/10 [@media(hover:hover)]:group-hover/card:-translate-y-0.5 [@media(hover:hover)]:group-hover/card:shadow-float"
	>
		<CachedImage
			src={art}
			alt={title}
			referer="https://movie.douban.com/"
			class="size-full object-cover"
		/>
		{#if rating}
			<span
				class="tnum absolute top-1.5 right-1.5 rounded-[6px] bg-black/58 px-1.5 py-[3px] text-footnote leading-none font-semibold text-white/95 backdrop-blur-[6px]"
			>
				{rating}
			</span>
		{/if}
	</div>
	<div class="min-w-0 px-px">
		<p {title} class="truncate text-body leading-[1.35] font-medium text-label">
			{title}
		</p>
		{#if caption}
			<p title={caption} class="mt-[3px] truncate text-footnote leading-[1.35] text-label-3">
				{caption}
			</p>
		{/if}
	</div>
</button>

<Menu bind:open={menuOpen} x={menuX} y={menuY} items={contextItems} />
