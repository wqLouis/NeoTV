<script lang="ts">
	/**
	 * Detailed download configuration sheet.
	 *
	 * Lets the viewer confirm the exact title, switch between available sources /
	 * lines, and choose which episodes to queue before any download starts.
	 * Episodes already queued or on disk are marked and cannot be picked twice.
	 */
	import {
		Check,
		CircleNotch,
		DownloadSimple,
		FilmStrip,
		HardDrives,
		WarningCircle,
		X
	} from 'phosphor-svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { formatEstimatedSize } from '#lib/utils/hls-estimate';

	export interface PickableEpisode {
		/** What the viewer reads: 第03集, 正片, SP1. */
		label: string;
		/** Already queued, running or on disk. */
		existing?: boolean;
	}

	export interface PickableSource {
		id: string;
		/** Source / line name shown on the chip. */
		label: string;
		/** Optional secondary hint (e.g. latency, quality, or line subtitle). */
		detail?: string;
	}

	let {
		open = $bindable(false),
		title,
		cover = '',
		episodes,
		summary = '',
		sources = [],
		selectedSourceId = '',
		onSourceChange,
		loading = false,
		loadingText = '正在解析线路与集数…',
		error = '',
		estimatedEpisodeBytes = null,
		estimatingSize = false,
		confirmLabel,
		busyText = '正在加入下载…',
		onconfirm
	}: {
		open?: boolean;
		title: string;
		cover?: string;
		episodes: PickableEpisode[];
		summary?: string;
		sources?: PickableSource[];
		selectedSourceId?: string;
		onSourceChange?: (id: string) => void;
		loading?: boolean;
		loadingText?: string;
		error?: string;
		/** Predicted byte size of one representative episode on the active line. */
		estimatedEpisodeBytes?: number | null;
		/** True while probing the active line's playlist for predicted size. */
		estimatingSize?: boolean;
		/** Overrides the footer button text; defaults to 下载 N 集 / 开始下载. */
		confirmLabel?: string;
		busyText?: string;
		onconfirm: (indices: number[]) => void | Promise<void>;
	} = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let busy = $state(false);
	/** Indices are the active source's own order; the set is what the footer counts. */
	let chosen = new SvelteSet<number>();

	const available = $derived(
		episodes
			.map((episode, index) => ({ episode, index }))
			.filter(({ episode }) => !episode.existing)
	);
	const count = $derived(chosen.size);
	const allChosen = $derived(available.length > 0 && count === available.length);
	const activeSource = $derived(sources.find((s) => s.id === selectedSourceId) ?? sources[0]);

	function resetSelection() {
		chosen.clear();
		/* For a single-episode film, pre-select it so the user can verify title + source and tap 下载 in one click. */
		if (available.length === 1 && episodes.length === 1) {
			chosen.add(available[0].index);
		}
	}

	$effect(() => {
		const el = dialogEl;
		if (!el) return;
		if (open) {
			if (!el.open) {
				busy = false;
				resetSelection();
				showDialog(el);
			}
		} else if (el.open) {
			hideDialog(el);
		}
	});

	/* When the episode list or source changes while open, reset selection cleanly. */
	$effect(() => {
		void selectedSourceId;
		void episodes;
		if (open && !busy) {
			resetSelection();
		}
	});

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		return enableLightDismissFallback(dialog);
	});

	function toggle(index: number) {
		if (chosen.has(index)) chosen.delete(index);
		else chosen.add(index);
	}

	function toggleAll() {
		if (allChosen) {
			chosen.clear();
			return;
		}
		for (const { index } of available) chosen.add(index);
	}

	function requestClose() {
		open = false;
	}

	async function confirm() {
		if (busy || loading || count === 0) return;
		busy = true;
		try {
			await onconfirm([...chosen].sort((a, b) => a - b));
			open = false;
		} finally {
			busy = false;
		}
	}

	const buttonLabel = $derived(
		confirmLabel ??
			(count === 0
				? '开始下载'
				: count === 1 && episodes.length === 1
					? '开始下载'
					: `下载 ${count} 集`)
	);

	const predictedTotalBytes = $derived(
		estimatedEpisodeBytes && estimatedEpisodeBytes > 0 && count > 0
			? estimatedEpisodeBytes * count
			: null
	);

	const footerHint = $derived.by(() => {
		if (busy) return busyText;
		if (loading) return loadingText;
		if (count === 0) {
			if (episodes.length > 0 && available.length === 0) return '所有集数均已在下载列表中';
			if (estimatedEpisodeBytes && estimatedEpisodeBytes > 0) {
				return `单集预计 ${formatEstimatedSize(estimatedEpisodeBytes)}`;
			}
			return '选择要下载的集数';
		}
		const sizePart = predictedTotalBytes
			? ` · 预计 ${formatEstimatedSize(predictedTotalBytes)}`
			: estimatingSize
				? ' · 正在估算大小…'
				: '';
		const sourcePart = !sizePart && activeSource ? ` · ${activeSource.label}` : '';
		return `已选 ${count} 集${sizePart}${sourcePart}`;
	});
</script>

<dialog
	bind:this={dialogEl}
	data-sheet
	closedby="any"
	aria-labelledby="episode-download-title"
	onclose={() => (open = false)}
	class="m-auto max-h-[min(44rem,calc(var(--app-h)-1.5rem))] w-[calc(100%-1.5rem)] max-w-[min(34rem,calc(var(--app-w)-2rem))] max-md:m-0 max-md:max-h-none max-md:w-[var(--app-w)] max-md:max-w-none"
>
	<div
		class="download-glass flex max-h-[min(44rem,calc(var(--app-h)-1.5rem))] flex-col overflow-hidden rounded-[22px] text-label focus-visible:outline-none max-md:h-[var(--app-h)] max-md:max-h-none max-md:rounded-none"
		data-panel
		tabindex="-1"
	>
		<header
			class="flex items-start gap-3.5 border-b border-sep/60 px-4 py-3.5 max-md:pt-[max(0.875rem,var(--safe-top))]"
		>
			{#if cover}
				<div
					class="relative h-14 w-10 shrink-0 overflow-hidden rounded-[8px] border border-sep/70 bg-fill shadow-card"
				>
					<CachedImage
						src={cover}
						alt=""
						referer={cover.includes('douban') ? 'https://movie.douban.com/' : undefined}
						lazy={false}
						class="size-full object-cover"
					/>
				</div>
			{:else}
				<div
					class="grid h-11 w-11 shrink-0 place-items-center rounded-[12px] border border-sep/70 bg-fill text-label-2"
					aria-hidden="true"
				>
					<FilmStrip size={20} weight="duotone" />
				</div>
			{/if}

			<div class="min-w-0 flex-1 pt-0.5">
				<div class="flex items-center gap-2">
					<span
						class="inline-flex items-center rounded-full bg-accent-soft px-2 py-0.5 text-[10.5px] font-semibold text-accent-text"
					>
						下载配置
					</span>
					{#if activeSource}
						<span class="truncate text-[11.5px] text-label-3">{activeSource.label}</span>
					{/if}
				</div>
				<h2
					id="episode-download-title"
					class="mt-1 truncate text-[16px] font-semibold tracking-[-0.015em] text-label"
				>
					{title}
				</h2>
				{#if summary}
					<p class="mt-0.5 truncate text-caption text-label-3">{summary}</p>
				{/if}
			</div>

			<button
				type="button"
				aria-label="关闭"
				onclick={requestClose}
				class="tap press grid size-8 shrink-0 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:bg-fill-2 hover:text-label max-md:size-11"
			>
				<X class="size-4" aria-hidden="true" />
			</button>
		</header>

		<div class="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain px-4 py-3.5">
			{#if sources.length > 0}
				<section aria-label="下载线路">
					<div class="mb-2 flex items-center justify-between gap-2">
						<span class="inline-flex items-center gap-1.5 text-[12px] font-medium text-label-2">
							<HardDrives size={13} aria-hidden="true" />
							下载线路
							{#if sources.length > 1}
								<span class="tnum text-label-3">({sources.length})</span>
							{/if}
						</span>
						{#if sources.length > 1}
							<span class="text-[11px] text-label-3">切换线路以对比片源和集数</span>
						{/if}
					</div>

					<div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="选择下载线路">
						{#each sources as source (source.id)}
							{@const active = source.id === (activeSource?.id ?? '')}
							<button
								type="button"
								role="radio"
								aria-checked={active}
								disabled={busy || (loading && active) || !onSourceChange}
								onclick={() => onSourceChange?.(source.id)}
								class="press inline-flex min-h-8 items-center gap-1.5 rounded-full border px-3 py-1 text-[12px] font-medium transition-colors max-md:min-h-9 {active
									? 'border-accent/45 bg-accent-soft text-accent-text'
									: 'border-sep/70 bg-fill/70 text-label-2 hover:bg-fill-2 hover:text-label'} disabled:cursor-default"
							>
								<span class="max-w-[12rem] truncate">{source.label}</span>
								{#if source.detail}
									<span class="tnum text-[10.5px] opacity-75">{source.detail}</span>
								{/if}
							</button>
						{/each}
					</div>
				</section>
			{/if}

			<section aria-label="选择集数">
				<div class="mb-2 flex items-center justify-between gap-2">
					<span class="text-[12px] font-medium text-label-2">
						选择集数
						{#if !loading && episodes.length > 0}
							<span class="tnum text-label-3">
								(共 {episodes.length} 集{#if available.length < episodes.length}，{episodes.length -
										available.length} 集已在列表{/if})
							</span>
						{/if}
					</span>

					{#if !loading && available.length > 1}
						<div class="flex items-center gap-1">
							{#if count > 0 && !allChosen}
								<button
									type="button"
									disabled={busy}
									onclick={() => chosen.clear()}
									class="press inline-flex h-7 items-center rounded-full px-2.5 text-[11.5px] font-medium text-label-3 transition-colors hover:bg-fill hover:text-label"
								>
									清空
								</button>
							{/if}
							<button
								type="button"
								disabled={busy}
								onclick={toggleAll}
								class="press inline-flex h-7 items-center rounded-full bg-fill/80 px-2.5 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill-2 hover:text-label"
							>
								{allChosen ? '取消全选' : `全选 ${available.length} 集`}
							</button>
						</div>
					{/if}
				</div>

				{#if loading}
					<div
						class="flex flex-col items-center justify-center gap-2.5 rounded-[14px] border border-sep/60 bg-fill/40 px-4 py-10 text-center"
					>
						<CircleNotch size={20} weight="bold" data-spinner class="animate-spin text-accent" />
						<p class="text-[12.5px] text-label-2">{loadingText}</p>
					</div>
				{:else if error}
					<div
						class="flex flex-col items-center justify-center gap-2 rounded-[14px] border border-sep/60 bg-fill/40 px-4 py-8 text-center"
					>
						<WarningCircle size={22} weight="fill" class="text-warn" aria-hidden="true" />
						<p class="text-[13px] font-medium text-label">{error}</p>
						{#if sources.length > 1}
							<p class="text-[11.5px] text-label-3">可以在上方切换其他线路重试</p>
						{/if}
					</div>
				{:else if episodes.length === 0}
					<div
						class="flex flex-col items-center justify-center gap-1.5 rounded-[14px] border border-sep/60 bg-fill/40 px-4 py-8 text-center"
					>
						<p class="text-[13px] text-label-2">这条线路没有可直接下载的播放列表</p>
						{#if sources.length > 1}
							<p class="text-[11.5px] text-label-3">请尝试在上方切换到其他线路</p>
						{/if}
					</div>
				{:else}
					<div class="grid grid-cols-2 gap-1.5 sm:grid-cols-3">
						{#each episodes as episode, index (index)}
							{@const checked = chosen.has(index)}
							<button
								type="button"
								role="checkbox"
								aria-checked={episode.existing ? true : checked}
								aria-disabled={episode.existing}
								disabled={episode.existing || busy}
								onclick={() => toggle(index)}
								class="press flex min-h-11 items-center gap-2 rounded-[11px] border px-2.5 py-2 text-left transition-colors {episode.existing
									? 'cursor-default border-sep/40 bg-fill/35 text-label-3'
									: checked
										? 'border-accent/50 bg-accent-soft/85 text-label'
										: 'border-sep/65 bg-fill/55 text-label hover:bg-fill-2'}"
							>
								<span
									class="grid size-[18px] shrink-0 place-items-center rounded-[6px] transition-colors {episode.existing
										? 'bg-fill-3 text-label-3'
										: checked
											? 'bg-accent text-accent-label'
											: 'bg-transparent shadow-[inset_0_0_0_1.5px_var(--sep-strong)]'}"
									aria-hidden="true"
								>
									{#if episode.existing || checked}
										<Check size={11} weight="bold" />
									{/if}
								</span>
								<span class="min-w-0 flex-1 truncate text-[12.5px] font-medium">
									{episode.label}
								</span>
								{#if episode.existing}
									<span class="shrink-0 text-[10px] text-label-3">已有</span>
								{/if}
							</button>
						{/each}
					</div>
				{/if}
			</section>
		</div>

		<footer
			class="flex items-center gap-3 border-t border-sep/60 px-4 py-3 pb-[max(0.75rem,var(--safe-bottom))]"
		>
			<p class="tnum min-w-0 flex-1 truncate text-[12px] text-label-2">
				{footerHint}
			</p>
			<button
				type="button"
				disabled={busy || loading || count === 0}
				onclick={confirm}
				class="press tap inline-flex h-9 shrink-0 items-center gap-1.5 rounded-full bg-accent px-4 text-[12.5px] font-semibold text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.28)] transition-opacity disabled:opacity-40 max-md:h-11 max-md:px-5"
			>
				{#if busy}
					<CircleNotch
						size={14}
						weight="bold"
						data-spinner
						class="animate-spin"
						aria-hidden="true"
					/>
				{:else}
					<DownloadSimple size={14} weight="bold" aria-hidden="true" />
				{/if}
				{busy ? '处理中…' : buttonLabel}
			</button>
		</footer>
	</div>
</dialog>

<style>
	.download-glass {
		background-color: color-mix(in srgb, var(--bg-elev) 72%, transparent);
		-webkit-backdrop-filter: blur(36px) saturate(195%);
		backdrop-filter: blur(36px) saturate(195%);
		border: 1px solid var(--glass-line);
		box-shadow:
			inset 0 1px 0 var(--glass-highlight),
			0 24px 60px -12px rgba(0, 0, 0, 0.45);
	}

	:global([data-perf='low']) .download-glass {
		background-color: var(--bg-elev);
		-webkit-backdrop-filter: none;
		backdrop-filter: none;
	}
</style>
