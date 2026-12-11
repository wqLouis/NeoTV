<script lang="ts">
	import { fetchImage } from '#lib/cache';
	import { FilmSlate } from 'phosphor-svelte';
	import { onMount } from 'svelte';

	interface Props {
		src: string;
		alt: string;
		class?: string;
		fallback?: string;
		referer?: string;
		aspectRatio?: string;
		lazy?: boolean;
		priority?: boolean;
	}

	let {
		src,
		alt,
		class: className = '',
		/** Optional replacement image; otherwise a themed placeholder is drawn. */
		fallback = '',
		referer,
		aspectRatio = '',
		lazy = true,
		priority = false
	}: Props = $props();

	let loaded = $state(false);
	let error = $state(false);
	let cachedSrc = $state('');
	let shouldLoad = $state(false);
	let containerElement = $state<HTMLDivElement | null>(null);

	onMount(() => {
		if (!lazy) {
			shouldLoad = true;
			return;
		}

		if (shouldLoad) return;

		const element = containerElement;
		if (!element) return;

		if (!('IntersectionObserver' in window)) {
			shouldLoad = true;
			return;
		}

		const observer = new IntersectionObserver(
			(entries) => {
				if (entries[0]?.isIntersecting) {
					shouldLoad = true;
					observer.disconnect();
				}
			},
			{ rootMargin: '400px' }
		);

		observer.observe(element);

		return () => observer.disconnect();
	});

	$effect(() => {
		loaded = false;
		error = false;
		cachedSrc = '';

		if (!shouldLoad || !src) return;

		if (src.startsWith('data:') || src.startsWith('blob:') || src.startsWith('/')) {
			cachedSrc = src;
			loaded = true;
			return;
		}

		let cancelled = false;

		fetchImage(src, referer)
			.then((result) => {
				if (cancelled) return;
				cachedSrc = result;
				loaded = true;
			})
			.catch(() => {
				if (cancelled) return;
				error = true;
				loaded = true;
			});

		return () => {
			cancelled = true;
		};
	});

	function handleImageError() {
		error = true;
		cachedSrc = '';
	}
</script>

<div
	bind:this={containerElement}
	class="relative overflow-hidden bg-fill {className}"
	style={aspectRatio ? `aspect-ratio: ${aspectRatio};` : undefined}
>
	{#if !loaded}
		<div
			class="absolute inset-0 animate-pulse bg-fill motion-reduce:animate-none"
			aria-hidden="true"
		></div>
	{:else if fallback && (error || !cachedSrc)}
		<img
			src={fallback}
			{alt}
			decoding="async"
			draggable="false"
			class="image-in absolute inset-0 h-full w-full object-cover"
			onerror={handleImageError}
		/>
	{:else if error || !cachedSrc}
		<!-- A missing cover should read as an empty slot, not a white box. -->
		<div
			class="absolute inset-0 grid place-items-center bg-fill-2 text-label-4"
			role="presentation"
		>
			<FilmSlate size={22} weight="light" aria-hidden="true" />
			<span class="sr-only">{alt}</span>
		</div>
	{:else}
		<img
			src={cachedSrc}
			{alt}
			loading={lazy ? 'lazy' : 'eager'}
			fetchpriority={priority ? 'high' : 'auto'}
			decoding="async"
			draggable="false"
			class="image-in absolute inset-0 h-full w-full object-cover"
			onerror={handleImageError}
		/>
	{/if}
</div>
