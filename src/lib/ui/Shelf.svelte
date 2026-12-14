<script lang="ts">
	import type { Snippet } from 'svelte';
	import { tick } from 'svelte';
	import { CaretLeft, CaretRight } from 'phosphor-svelte';
	import { prefersReducedMotion } from '#lib/utils/motion';

	let {
		title,
		subtitle,
		children,
		more
	}: {
		title: string;
		subtitle?: string;
		children: Snippet;
		more?: { label?: string; onClick: () => void };
	} = $props();

	let scroller = $state<HTMLDivElement | null>(null);
	let atStart = $state(true);
	let atEnd = $state(true);
	let scrollable = $state(false);

	function measure() {
		const el = scroller;
		if (!el) return;
		atStart = el.scrollLeft <= 2;
		atEnd = el.scrollLeft + el.clientWidth >= el.scrollWidth - 2;
		scrollable = el.scrollWidth > el.clientWidth + 4;
	}

	$effect(() => {
		const el = scroller;
		if (!el) return;
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(el);
		/* Items arrive asynchronously (and shelf kind switches swap them), while
		   the rail's own box stays the same size; watch the content, not just it. */
		let frame = 0;
		const mutations = new MutationObserver(() => {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(measure);
		});
		mutations.observe(el, { childList: true, subtree: true });
		return () => {
			cancelAnimationFrame(frame);
			observer.disconnect();
			mutations.disconnect();
		};
	});

	async function scrollBy(direction: 1 | -1) {
		const el = scroller;
		if (!el) return;
		el.scrollBy({
			left: direction * el.clientWidth * 0.82,
			behavior: prefersReducedMotion() ? 'auto' : 'smooth'
		});
		await tick();
	}
</script>

<section class="defer-paint group/shelf relative">
	<header class="mb-2 flex items-end justify-between gap-3">
		<div class="min-w-0">
			<h2 class="text-title-3 text-label">{title}</h2>
			{#if subtitle}
				<p class="mt-0.5 text-footnote text-label-3">{subtitle}</p>
			{/if}
		</div>
		{#if more}
			<button
				type="button"
				onclick={more.onClick}
				class="inline-flex min-h-7 shrink-0 items-center rounded-control px-2 text-footnote font-medium text-label-2 transition-colors hover:text-accent-text pointer-coarse:min-h-11"
			>
				{more.label ?? '全部'}
			</button>
		{/if}
	</header>

	<div class="shelf-rail relative">
		<div
			bind:this={scroller}
			onscroll={measure}
			class="snap-x-mandatory flex gap-3 overflow-x-auto px-[calc(var(--page-x)+1.5rem)] py-1.5"
			style="margin-inline: calc(var(--page-x) * -1)"
		>
			{@render children()}
		</div>

		<div
			class="edge-fade edge-fade-l top-0 bottom-1.5"
			data-visible={!atStart}
			aria-hidden="true"
		></div>
		<div
			class="edge-fade edge-fade-r top-0 bottom-1.5"
			data-visible={!atEnd}
			aria-hidden="true"
		></div>

		{#if scrollable}
			<button
				type="button"
				aria-label="向左滚动"
				disabled={atStart}
				data-visible={!atStart}
				onclick={() => scrollBy(-1)}
				class="edge-arrow edge-arrow-l"
			>
				<CaretLeft size={12} weight="bold" aria-hidden="true" />
			</button>
			<button
				type="button"
				aria-label="向右滚动"
				disabled={atEnd}
				data-visible={!atEnd}
				onclick={() => scrollBy(1)}
				class="edge-arrow edge-arrow-r"
			>
				<CaretRight size={12} weight="bold" aria-hidden="true" />
			</button>
		{/if}
	</div>
</section>
