<script lang="ts" generics="T extends { id: string | number }">
	import type { Snippet } from 'svelte';

	const PRELOAD_DISTANCE = 480;

	let {
		items,
		loading = false,
		loadingMore = false,
		hasMore = false,
		moreFailed = false,
		moreErrorText = '更多内容没有载入，网络可能中断了。',
		onLoadMore,
		card
	}: {
		items: T[];
		loading?: boolean;
		loadingMore?: boolean;
		hasMore?: boolean;
		moreFailed?: boolean;
		moreErrorText?: string;
		onLoadMore: () => void;
		card: Snippet<[T]>;
	} = $props();

	let gridEl = $state<HTMLDivElement | null>(null);
	let sentinel = $state<HTMLDivElement | null>(null);
	let columns = $state(4);
	let atEnd = $state(false);

	const skeletonCount = $derived.by(() => {
		const rem = items.length % columns;
		return rem === 0 ? columns : columns - rem;
	});

	$effect(() => {
		const el = gridEl;
		if (!el) return;
		const measure = () => {
			const value = getComputedStyle(el).gridTemplateColumns;
			columns = Math.max(1, value.split(' ').filter(Boolean).length);
		};
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(el);
		return () => observer.disconnect();
	});

	$effect(() => {
		const el = sentinel;
		atEnd = false;
		if (!el) return;
		const root = el.closest('main');
		const observer = new IntersectionObserver(
			(entries) => {
				atEnd = Boolean(entries[0]?.isIntersecting);
			},
			{ root, rootMargin: `${PRELOAD_DISTANCE}px 0px` }
		);
		observer.observe(el);
		return () => observer.disconnect();
	});

	$effect(() => {
		if (!atEnd || loading || loadingMore || moreFailed || !hasMore) return;
		onLoadMore();
	});
</script>

<div
	bind:this={gridEl}
	class="grid grid-cols-3 gap-x-3 gap-y-5 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7"
	aria-busy={loading || loadingMore}
>
	{#if loading && items.length === 0}
		{#each Array.from({ length: columns * 2 }, (_, i) => `s${i}`) as key (key)}
			<div>
				<div class="skeleton aspect-2/3 w-full rounded-tile"></div>
				<div class="skeleton mt-2 h-3 w-3/4 rounded-full"></div>
				<div class="skeleton mt-1.5 h-2.5 w-1/2 rounded-full"></div>
			</div>
		{/each}
	{:else}
		{#each items as item (item.id)}
			{@render card(item)}
		{/each}
		{#if loadingMore}
			{#each Array.from({ length: skeletonCount }, (_, i) => `m${i}`) as key (key)}
				<div>
					<div class="skeleton aspect-2/3 w-full rounded-tile"></div>
					<div class="skeleton mt-2 h-3 w-3/4 rounded-full"></div>
					<div class="skeleton mt-1.5 h-2.5 w-1/2 rounded-full"></div>
				</div>
			{/each}
		{/if}
	{/if}
</div>

<div bind:this={sentinel} class="h-px w-full" aria-hidden="true"></div>

{#if moreFailed}
	<div class="flex flex-wrap items-center justify-center gap-3 py-6">
		<p class="text-footnote text-label-3">{moreErrorText}</p>
		<button
			type="button"
			onclick={onLoadMore}
			class="press h-8 rounded-full border border-sep bg-fill/60 px-3.5 text-footnote font-medium text-label transition-colors hover:bg-fill-2 pointer-coarse:h-11"
		>
			重试
		</button>
	</div>
{:else if !loading && !loadingMore && !hasMore && items.length > 0}
	<p class="py-6 text-center text-footnote text-label-3">已经到底了</p>
{/if}
