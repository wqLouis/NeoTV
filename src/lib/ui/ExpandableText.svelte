<script lang="ts">
	/**
	 * Long copy that opens where it stands.
	 *
	 * A 简介 is a paragraph, not a page: collapsed it keeps six lines and a hint
	 * that there is more, and opening it grows the paragraph in place instead of
	 * snapping to the full height. Height is the only animated property, measured
	 * from the real content (`scrollHeight`), so the same component works for a
	 * two-line blurb and a forty-line synopsis.
	 */
	import { tick } from 'svelte';

	let {
		text,
		lines = 6,
		expandLabel = '展开简介',
		collapseLabel = '收起简介',
		class: className = ''
	}: {
		text: string;
		/** Lines kept while collapsed. */
		lines?: number;
		expandLabel?: string;
		collapseLabel?: string;
		class?: string;
	} = $props();

	let open = $state(false);
	/* The button only exists when the copy is actually clipped: a one-line 简介
	   must not offer to expand into itself. */
	let clipped = $state(false);
	let paragraph = $state<HTMLParagraphElement | null>(null);
	/* Collapsed height in `em` so it tracks the line height at every UI scale. */
	const collapsed = $derived(`${lines * 1.625}em`);
	/* Six lines of `leading-relaxed`; the effect below re-measures from `lines`. */
	let height = $state('9.75em');

	$effect(() => {
		/* A new film is a new paragraph: back to the folded state, then measure. */
		void text;
		open = false;
		clipped = false;
		height = collapsed;
	});

	$effect(() => {
		if (open) return;
		void text;
		void measure();
	});

	/* Reopened or rotated while open: the measured height has to follow the text. */
	$effect(() => {
		if (!open) return;
		const onResize = () => {
			if (paragraph) height = `${paragraph.scrollHeight}px`;
		};
		window.addEventListener('resize', onResize);
		return () => window.removeEventListener('resize', onResize);
	});

	async function measure() {
		await tick();
		const el = paragraph;
		if (!el || open) return;
		/* Sticky: a fold in progress clips the box itself, and an open 简介 must
		   keep its way back to the folded state. */
		if (el.scrollHeight > el.clientHeight + 2) clipped = true;
	}

	function toggle() {
		const el = paragraph;
		if (!el) return;
		if (open) {
			/* Freeze the height that is on screen so the fold has a start value. */
			height = `${el.getBoundingClientRect().height}px`;
			open = false;
			requestAnimationFrame(() =>
				requestAnimationFrame(() => {
					height = collapsed;
				})
			);
			return;
		}
		open = true;
		height = `${el.scrollHeight}px`;
	}
</script>

<p
	bind:this={paragraph}
	class="overflow-hidden text-caption leading-relaxed whitespace-pre-line text-label-2 transition-[max-height] duration-(--dur-3) ease-(--ease-standard) {className}"
	style:max-height={height}
>
	{text}
</p>

{#if clipped || open}
	<button
		type="button"
		aria-expanded={open}
		onclick={toggle}
		class="press mt-1 inline-flex items-center gap-1 text-caption font-medium text-accent-text pointer-coarse:min-h-11"
	>
		<span>{open ? collapseLabel : expandLabel}</span>
	</button>
{/if}
