<script lang="ts">
	import { fetchImage } from '#lib/cache';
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

	const FALLBACK_IMAGE =
		"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 300 450'%3E%3Crect width='300' height='450' fill='%23e5e5e5'/%3E%3Ctext x='150' y='232' text-anchor='middle' font-family='sans-serif' font-size='20' fill='%23737373'%3E%E6%97%A0%E5%B0%81%E9%9D%A2%3C/text%3E%3C/svg%3E";

	let {
		src,
		alt,
		class: className = '',
		fallback = FALLBACK_IMAGE,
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
	{:else}
		<img
			src={error || !cachedSrc ? fallback : cachedSrc}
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
