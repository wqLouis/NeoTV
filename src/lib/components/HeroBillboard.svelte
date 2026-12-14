<script lang="ts">
	import type { Snippet } from 'svelte';
	import { Play, Heart } from 'phosphor-svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { prefersReducedMotion } from '#lib/utils/motion';

	export interface BillboardItem {
		id: string;
		title: string;
		cover: string;
		referer?: string;
		scoreLabel?: string;
		meta?: string;
		credits?: string;
		infoLine?: string;
	}

	let {
		item,
		upNext = [],
		favourited = false,
		onPlay,
		onToggleFavourite,
		onPromote,
		extraAction,
		headingId = 'featured-title'
	}: {
		item: BillboardItem;
		upNext?: { id: string; title: string; cover: string; referer?: string }[];
		favourited?: boolean;
		onPlay: () => void;
		onToggleFavourite: () => void;
		onPromote?: (id: string) => void;
		extraAction?: Snippet;
		headingId?: string;
	} = $props();

	let washLeaving = $state<string | null>(null);
	let washCut = $state(0);
	let lastCover = $state<string | null>(null);
	let washTimer: ReturnType<typeof setTimeout> | null = null;

	$effect(() => {
		const nextCover = item.cover;
		if (lastCover && lastCover !== nextCover) {
			washLeaving = lastCover;
			washCut += 1;
			if (washTimer) clearTimeout(washTimer);
			washTimer = setTimeout(() => {
				washLeaving = null;
				washTimer = null;
			}, 720);
		}
		lastCover = nextCover;
		return () => {
			if (washTimer) clearTimeout(washTimer);
		};
	});

	function pointerDepth(node: HTMLElement) {
		if (
			typeof window === 'undefined' ||
			prefersReducedMotion() ||
			!window.matchMedia('(hover: hover) and (pointer: fine)').matches
		) {
			return;
		}
		const onMove = (event: PointerEvent) => {
			const rect = node.getBoundingClientRect();
			if (rect.width === 0 || rect.height === 0) return;
			const px = ((event.clientX - rect.left) / rect.width - 0.5) * 2;
			const py = ((event.clientY - rect.top) / rect.height - 0.5) * 2;
			node.style.setProperty('--px', px.toFixed(3));
			node.style.setProperty('--py', py.toFixed(3));
		};
		const onLeave = () => {
			node.style.setProperty('--px', '0');
			node.style.setProperty('--py', '0');
		};
		node.addEventListener('pointermove', onMove, { passive: true });
		node.addEventListener('pointerleave', onLeave);
		return {
			destroy() {
				node.removeEventListener('pointermove', onMove);
				node.removeEventListener('pointerleave', onLeave);
			}
		};
	}
</script>

<section aria-labelledby={headingId} class="animate-rise mb-9">
	<figure
		style="--fan-count: {Math.max(1, upNext.length)}"
		class="billboard relative mx-auto flex min-h-[13rem] max-w-[74rem] flex-col justify-center overflow-hidden rounded-[20px] bg-elev shadow-panel sm:min-h-[15rem] lg:rounded-[22px] xl:h-[24rem]"
		use:pointerDepth
	>
		<div class="billboard-ambient" aria-hidden="true">
			{#key item.id}
				<div class="billboard-wash">
					<CachedImage
						src={item.cover}
						alt=""
						class="billboard-wash-art bg-transparent"
						referer={item.referer}
						lazy={false}
						priority
					/>
				</div>
			{/key}
			{#if washLeaving}
				{#key washCut}
					<div class="billboard-wash billboard-wash--leaving">
						<CachedImage
							src={washLeaving}
							alt=""
							class="billboard-wash-art bg-transparent"
							referer={item.referer}
							lazy={false}
						/>
					</div>
				{/key}
			{/if}
		</div>
		<div class="billboard-sheen" aria-hidden="true"></div>
		<div class="billboard-scrim" aria-hidden="true"></div>

		<div
			class="billboard-body relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8 xl:h-full xl:p-0"
		>
			<button
				type="button"
				onclick={onPlay}
				class="billboard-poster hidden aspect-2/3 w-[8rem] shrink-0 overflow-hidden rounded-tile shadow-float outline-none focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent sm:block sm:w-[9rem] lg:w-[11rem] xl:h-full xl:w-auto xl:rounded-none xl:shadow-none"
				aria-label={`播放《${item.title}》`}
			>
				<CachedImage
					src={item.cover}
					alt={item.title}
					class="aspect-2/3 w-full object-cover"
					referer={item.referer}
					lazy={false}
					priority
				/>
			</button>

			<div class="billboard-copy-col min-w-0 flex-1">
				<div aria-live="polite">
					{#key item.id}
						<div class="billboard-copy">
							<h2
								id={headingId}
								class="text-shadow-hero text-[1.75rem] leading-[1.06] font-bold tracking-[-0.025em] text-balance text-label sm:text-[2.125rem] lg:text-[2.5rem] xl:text-[2.75rem] 2xl:text-[3rem]"
							>
								{item.title}
							</h2>
							<div
								class="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-subhead text-label-2"
							>
								{#if item.scoreLabel}
									<span class="tnum font-semibold text-accent-text">{item.scoreLabel}</span>
								{/if}
								{#if item.meta}
									<span>{item.meta}</span>
								{/if}
							</div>
							{#if item.credits}
								<p
									title={item.credits}
									class="mt-1.5 max-w-[46ch] truncate text-subhead text-label-3"
								>
									{item.credits}
								</p>
							{/if}
							{#if item.infoLine}
								<p
									title={item.infoLine}
									class="mt-0.5 max-w-[46ch] truncate text-footnote text-label-3"
								>
									{item.infoLine}
								</p>
							{/if}
						</div>
					{/key}
				</div>

				<div class="mt-4 flex flex-wrap items-center gap-2">
					<button
						type="button"
						onclick={onPlay}
						class="press group/play inline-flex h-9 items-center gap-1.5 rounded-full bg-accent px-4.5 text-body font-semibold text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.4),0_4px_14px_-6px_rgba(0,0,0,0.55)] transition-[filter] hover:brightness-105 pointer-coarse:h-11"
					>
						<Play
							size={13}
							weight="fill"
							class="transition-transform duration-(--dur-2) ease-(--ease-standard) group-hover/play:translate-x-0.5"
							aria-hidden="true"
						/>
						立即播放
					</button>
					<button
						type="button"
						onclick={onToggleFavourite}
						class="press glass inline-flex h-9 items-center gap-1.5 rounded-full px-3.5 text-body font-medium text-label pointer-coarse:h-11"
						aria-pressed={favourited}
					>
						<Heart
							size={14}
							weight={favourited ? 'fill' : 'regular'}
							class={favourited ? 'text-accent-text' : ''}
							aria-hidden="true"
						/>
						{favourited ? '已收藏' : '收藏'}
					</button>
					{@render extraAction?.()}
				</div>

				{#if upNext.length > 0 && onPromote}
					<ul class="billboard-fan" aria-label="换一部推荐">
						{#each upNext as sibling (sibling.id)}
							<li class="billboard-fan-item">
								<button
									type="button"
									onclick={() => onPromote(sibling.id)}
									class="billboard-fan-button"
									aria-label={`推荐《${sibling.title}》`}
									title={sibling.title}
								>
									<CachedImage
										src={sibling.cover}
										alt=""
										class="size-full"
										referer={sibling.referer}
									/>
								</button>
							</li>
						{/each}
					</ul>
				{/if}
			</div>
		</div>
	</figure>
</section>

<style>
	.billboard {
		--px: 0;
		--py: 0;
		--wash-o: 0.6;
		--sheen: rgba(0, 0, 0, 0.05);
		--card: clamp(3.5rem, 4.6vw, 5rem);
		--fan-overlap: calc(var(--card) * -0.26);
		--fan-w: calc(var(--fan-count) * var(--card) + (var(--fan-count) - 1) * var(--fan-overlap));
		position: relative;
		isolation: isolate;
	}

	@media (min-width: 80rem) {
		.billboard {
			--card: clamp(4.5rem, 8vw, 6rem);
		}
		.billboard-copy-col {
			padding: 2rem calc(clamp(1rem, 2.2vw, 2.25rem) + var(--fan-w) + 1.5rem) 2rem 0;
		}
		.billboard-poster {
			-webkit-mask-image: linear-gradient(
				to right,
				#000 62%,
				rgba(0, 0, 0, 0.55) 84%,
				transparent 100%
			);
			mask-image: linear-gradient(to right, #000 62%, rgba(0, 0, 0, 0.55) 84%, transparent 100%);
		}
	}

	:global(.dark) .billboard {
		--wash-o: 0.8;
		--sheen: rgba(255, 255, 255, 0.09);
	}

	.billboard-ambient {
		position: absolute;
		inset: 0;
		pointer-events: none;
		transform: translate3d(calc(var(--px) * -14px), calc(var(--py) * -10px), 0);
		transition: transform 620ms var(--ease-soft);
	}

	.billboard-wash {
		position: absolute;
		inset: -14%;
		animation: wash-in 640ms var(--ease-out) both;
	}

	.billboard-wash--leaving {
		animation: wash-out 700ms var(--ease-out) both;
	}

	:global(.billboard-wash-art) {
		width: 100%;
		height: 100%;
		filter: blur(64px) saturate(270%) brightness(0.74) contrast(1.2);
		opacity: var(--wash-o);
		transform: scale(1.55);
	}

	@keyframes wash-in {
		from {
			opacity: 0;
		}
	}

	@keyframes wash-out {
		to {
			opacity: 0;
		}
	}

	@media (prefers-reduced-motion: no-preference) {
		:global(.billboard-wash-art) {
			animation: wash-drift 36s ease-in-out infinite alternate;
		}
		@keyframes wash-drift {
			from {
				transform: scale(1.5) translate3d(-1.2%, -1%, 0);
			}
			to {
				transform: scale(1.6) translate3d(1.4%, 1%, 0);
			}
		}
	}

	.billboard-sheen {
		position: absolute;
		inset: 0;
		pointer-events: none;
		background: radial-gradient(
			42% 66% at calc(50% + var(--px) * 44%) calc(50% + var(--py) * 48%),
			var(--sheen),
			transparent 72%
		);
		opacity: 0;
		transition: opacity 460ms var(--ease-out);
	}

	@media (hover: hover) and (pointer: fine) {
		.billboard:hover .billboard-sheen {
			opacity: 1;
		}
	}

	.billboard-scrim {
		position: absolute;
		inset: 0;
		pointer-events: none;
		background: linear-gradient(
			101deg,
			var(--bg-elev) 0%,
			color-mix(in srgb, var(--bg-elev) 84%, transparent) 18%,
			color-mix(in srgb, var(--bg-elev) 52%, transparent) 40%,
			color-mix(in srgb, var(--bg-elev) 22%, transparent) 60%,
			color-mix(in srgb, var(--bg-elev) 6%, transparent) 76%,
			transparent 92%
		);
	}

	.billboard-poster {
		transform: perspective(1000px) rotateY(calc(var(--px) * 8deg)) rotateX(calc(var(--py) * -7deg));
		transition:
			transform 620ms var(--ease-soft),
			scale 320ms var(--ease-standard);
	}

	@media (hover: hover) and (pointer: fine) {
		.billboard-poster:hover {
			scale: 1.02;
		}
	}

	:global([data-perf='low']) .billboard-poster {
		transform: none;
	}

	:global([data-perf='low']) .billboard-ambient,
	:global([data-perf='low']) .billboard-sheen {
		display: none;
	}

	.billboard-copy {
		animation: copy-in 320ms var(--ease-out) both;
	}

	@keyframes copy-in {
		from {
			opacity: 0;
			translate: 0 6px;
		}
	}

	.billboard-fan {
		display: flex;
		align-items: center;
		justify-content: flex-start;
		margin: 1.15rem 0 0.35rem;
		padding: 0;
		list-style: none;
	}

	@media (min-width: 80rem) {
		.billboard-fan {
			position: absolute;
			top: 50%;
			right: clamp(1rem, 2.2vw, 2.25rem);
			margin: 0;
			translate: 0 -50%;
		}
	}

	.billboard-fan-item {
		--tilt: 0deg;
		--lift: 0rem;
		position: relative;
		margin-left: var(--fan-overlap);
		transform: translateY(var(--lift)) rotate(var(--tilt));
		transform-origin: 50% 80%;
		transition:
			transform 320ms var(--ease-standard),
			opacity 240ms var(--ease-standard);
	}

	.billboard-fan-item:first-child {
		margin-left: 0;
	}

	.billboard-fan-item:nth-child(1) {
		--tilt: -9deg;
		--lift: 0.05rem;
		z-index: 1;
	}

	.billboard-fan-item:nth-child(2) {
		--tilt: -1.5deg;
		--lift: -0.3rem;
		z-index: 2;
	}

	.billboard-fan-item:nth-child(3) {
		--tilt: 7deg;
		--lift: 0.1rem;
		z-index: 3;
	}

	@media (hover: hover) and (pointer: fine) {
		.billboard-fan:has(.billboard-fan-item:hover) .billboard-fan-item:not(:hover) {
			opacity: 0.45;
		}

		.billboard-fan-item:hover {
			--tilt: 0deg;
			--lift: -0.6rem;
			z-index: 4;
		}

		.billboard-fan-item:hover .billboard-fan-button {
			scale: 1.06;
			box-shadow:
				0 0 0 1px rgba(255, 255, 255, 0.16),
				0 16px 30px -12px rgba(0, 0, 0, 0.8);
		}
	}

	.billboard-fan-item:has(button:focus-visible) {
		--tilt: 0deg;
		--lift: -0.6rem;
		z-index: 4;
	}

	.billboard-fan-item:has(button:focus-visible) .billboard-fan-button {
		scale: 1.06;
	}

	.billboard-fan-button {
		display: block;
		width: var(--card);
		aspect-ratio: 2 / 3;
		overflow: hidden;
		border-radius: 9px;
		cursor: pointer;
		outline: none;
		transition:
			scale 320ms var(--ease-standard),
			box-shadow 240ms var(--ease-standard);
		box-shadow:
			0 0 0 1px rgba(255, 255, 255, 0.09),
			0 10px 24px -10px rgba(0, 0, 0, 0.72);
	}

	.billboard-fan-button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 3px;
	}
</style>
