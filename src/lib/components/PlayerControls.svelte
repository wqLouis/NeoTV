<script lang="ts">
	import {
		ArrowClockwise,
		ArrowCounterClockwise,
		ArrowsInSimple,
		ArrowsOutSimple,
		Bug,
		CaretLeft,
		ListDashes,
		Pause,
		Play,
		Sliders,
		SpeakerHigh,
		SpeakerSlash,
		X
	} from 'phosphor-svelte';
	import { formatDuration } from '#lib/utils/format';

	interface CacheStats {
		count: number;
		bytes: number;
	}

	interface LogLine {
		timestamp: number;
		message: string;
		type: 'log' | 'warn' | 'error';
	}

	interface Props {
		currentTime: number;
		duration: number;
		buffered?: number;
		playing: boolean;
		muted: boolean;
		volume: number;
		fullscreen: boolean;
		ready?: boolean;
		showControls: boolean;
		showFullscreenButton: boolean;
		showSettings?: boolean;
		title?: string;
		sourceName?: string;
		episodeLabel?: string;
		episodeCount?: number;
		showDebug?: boolean;
		workerCount?: number;
		cacheStats?: CacheStats | null;
		logs?: LogLine[];
		onReturn?: () => void;
		onTogglePlay: () => void;
		onSeek: (value: number) => void;
		onSeekRelative?: (delta: number) => void;
		onToggleMute: () => void;
		onVolumeChange: (value: number) => void;
		onToggleFullscreen: () => void;
		onOpenSettings?: () => void;
		onOpenEpisodes?: () => void;
		onToggleDebug?: () => void;
		onUpdateCacheStats?: () => void;
		onSetWorkerCount?: (count: number) => void;
		onStopPreloader?: () => void;
	}

	let {
		currentTime,
		duration,
		buffered = 0,
		playing,
		muted,
		volume,
		fullscreen,
		ready = true,
		showControls,
		showFullscreenButton,
		showSettings = false,
		title = '',
		sourceName = '',
		episodeLabel = '',
		episodeCount = 0,
		showDebug = false,
		workerCount = 6,
		cacheStats = null,
		logs = [],
		onReturn,
		onTogglePlay,
		onSeek,
		onSeekRelative,
		onToggleMute,
		onVolumeChange,
		onToggleFullscreen,
		onOpenSettings,
		onOpenEpisodes,
		onToggleDebug,
		onUpdateCacheStats,
		onSetWorkerCount,
		onStopPreloader
	}: Props = $props();

	/* Scrubbing previews the target time locally instead of mutating a prop. */
	let dragTime = $state<number | null>(null);
	let dragging = $state(false);
	let hoverTime = $state<number | null>(null);
	let barEl = $state<HTMLDivElement | null>(null);

	const shownTime = $derived(dragTime ?? currentTime);
	const playedPct = $derived(duration > 0 ? Math.min(100, (shownTime / duration) * 100) : 0);
	const bufferedPct = $derived(
		duration > 0 ? Math.min(100, Math.max(playedPct, (buffered / duration) * 100)) : 0
	);
	const remaining = $derived(duration > 0 ? Math.max(0, duration - shownTime) : 0);
	const paused = $derived(!playing);
	const hasEpisodes = $derived(episodeCount > 0);
	const metaLine = $derived([sourceName, episodeLabel].filter(Boolean).join(' · '));

	const chrome = 'border border-white/12 bg-[var(--player-chrome)] shadow-float backdrop-blur-xl';
	const iconButton =
		'press grid place-items-center rounded-full text-white/85 transition-colors hover:bg-white/14 hover:text-white';
	const pill =
		'press inline-flex h-9 shrink-0 items-center gap-1.5 rounded-full border border-white/12 bg-[var(--player-chrome)] px-3.5 text-[12.5px] font-semibold text-white/90 shadow-float backdrop-blur-xl transition-colors hover:bg-white/14 hover:text-white';

	const hudVisible = $derived(showControls && ready && !showSettings);

	function formatBytes(bytes: number): string {
		if (bytes < 1024) return `${bytes} B`;
		if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
		if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
		return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
	}

	function handleScrubStart() {
		dragging = true;
		dragTime = currentTime;
	}

	function handleScrub(value: number) {
		dragTime = value;
		onSeek(value);
	}

	function handleScrubEnd() {
		dragging = false;
		dragTime = null;
	}

	function handleBarMove(event: PointerEvent) {
		const rect = barEl?.getBoundingClientRect();
		if (!rect || rect.width === 0 || duration <= 0) return;
		const ratio = Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
		hoverTime = ratio * duration;
	}

	function clearHover() {
		hoverTime = null;
	}
</script>

<div
	class="player-hud pointer-events-none absolute inset-0 z-50 flex flex-col justify-between transition-opacity duration-300 {hudVisible
		? 'opacity-100'
		: 'opacity-0'}"
	inert={!hudVisible}
	onkeydown={(event) => event.key === 'Escape' && event.stopPropagation()}
	role="presentation"
>
	<!--
		Paused curtain: the reference pause screen, in NeoTV's language. The
		title and metadata sit on the gradient; only the controls take pointers,
		so a click on the film itself resumes playback.
	-->
	{#if paused && ready}
		<div class="pointer-events-none absolute inset-0 flex flex-col justify-end">
			<div
				class="absolute inset-0 bg-linear-to-t from-black/92 via-black/42 to-transparent"
				aria-hidden="true"
			></div>
			<div
				class="absolute inset-0 bg-linear-to-r from-black/60 via-black/15 to-transparent"
				aria-hidden="true"
			></div>
			<div
				class="absolute inset-x-0 top-0 h-24 bg-linear-to-b from-black/55 to-transparent"
				aria-hidden="true"
			></div>

			<div class="absolute top-3 left-3 z-20">
				<button
					type="button"
					class="pointer-events-auto {chrome} {iconButton} size-9"
					aria-label="返回"
					onclick={() => onReturn?.()}
				>
					<CaretLeft size={15} weight="bold" aria-hidden="true" />
				</button>
			</div>

			<div
				class="relative z-10 px-[clamp(1rem,4.5vw,3.5rem)] pb-[max(1.25rem,env(safe-area-inset-bottom))]"
			>
				{#if title}
					<div class="animate-rise max-w-[min(48rem,86vw)]">
						<h1
							class="text-shadow-hero text-[clamp(1.75rem,4.4vw,3.5rem)] leading-[1.04] font-bold tracking-[-0.025em] text-balance text-white"
						>
							{title}
						</h1>
						{#if metaLine}
							<p class="mt-2 text-[13px] font-medium text-white/72">{metaLine}</p>
						{/if}
					</div>
				{/if}

				<!-- Primary transport: back 10, play, forward 10. -->
				<div class="mt-4 flex items-center gap-2.5">
					<button
						type="button"
						class="pointer-events-auto {chrome} {iconButton} size-11"
						aria-label="快退 10 秒"
						title="快退 10 秒（←）"
						onclick={() => onSeekRelative?.(-10)}
					>
						<span class="flex flex-col items-center gap-[3px]">
							<ArrowCounterClockwise size={17} weight="bold" aria-hidden="true" />
							<span class="text-[8px] leading-none font-bold tracking-tight">10</span>
						</span>
					</button>

					<button
						type="button"
						class="press pointer-events-auto grid size-14 place-items-center rounded-full bg-accent text-accent-label shadow-float transition-[filter] hover:brightness-105"
						aria-label={playing ? '暂停' : '播放'}
						onclick={onTogglePlay}
					>
						{#if playing}
							<Pause size={22} weight="fill" aria-hidden="true" />
						{:else}
							<Play size={22} weight="fill" class="ml-0.5" aria-hidden="true" />
						{/if}
					</button>

					<button
						type="button"
						class="pointer-events-auto {chrome} {iconButton} size-11"
						aria-label="快进 10 秒"
						title="快进 10 秒（→）"
						onclick={() => onSeekRelative?.(10)}
					>
						<span class="flex flex-col items-center gap-[3px]">
							<ArrowClockwise size={17} weight="bold" aria-hidden="true" />
							<span class="text-[8px] leading-none font-bold tracking-tight">10</span>
						</span>
					</button>
				</div>

				<!-- Scrubber: track spans the frame, thumb only appears on intent. -->
				<div class="mt-5">
					{@render scrubber(false)}
					<div class="mt-1.5 flex items-baseline justify-between text-[11.5px] text-white/65">
						<span class="tnum font-medium text-white/80">{formatDuration(shownTime)}</span>
						<span class="tnum font-medium">
							{duration > 0 ? formatDuration(duration) : '--:--'}
						</span>
					</div>
				</div>

				<!-- What Netflix puts in More Info / Episodes, using our own actions. -->
				<div class="mt-4 flex flex-wrap items-center gap-2">
					{#if hasEpisodes}
						<button
							type="button"
							class="pointer-events-auto {pill}"
							onclick={() => onOpenEpisodes?.()}
						>
							<ListDashes size={14} weight="bold" aria-hidden="true" />
							选集
						</button>
					{/if}
					<button
						type="button"
						class="pointer-events-auto {pill}"
						onclick={() => onOpenSettings?.()}
					>
						<Sliders size={14} weight="bold" aria-hidden="true" />
						播放设置
					</button>

					<div class="ml-auto flex items-center gap-1.5">
						<button
							type="button"
							class="pointer-events-auto {chrome} {iconButton} size-9"
							aria-label={muted ? '取消静音' : '静音'}
							onclick={onToggleMute}
						>
							{#if muted || volume === 0}
								<SpeakerSlash size={15} aria-hidden="true" />
							{:else}
								<SpeakerHigh size={15} aria-hidden="true" />
							{/if}
						</button>
						<input
							type="range"
							aria-label="音量"
							min="0"
							max="1"
							step="0.01"
							value={muted ? 0 : volume}
							oninput={(event) => onVolumeChange(parseFloat(event.currentTarget.value))}
							class="hidden h-6 w-20 cursor-pointer appearance-none bg-transparent outline-none sm:block
								[&::-moz-range-thumb]:size-2.5 [&::-moz-range-thumb]:appearance-none [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border-0 [&::-moz-range-thumb]:bg-white
								[&::-moz-range-track]:h-1 [&::-moz-range-track]:rounded-full [&::-moz-range-track]:bg-white/28
								[&::-webkit-slider-runnable-track]:h-1 [&::-webkit-slider-runnable-track]:rounded-full [&::-webkit-slider-runnable-track]:bg-white/28
								[&::-webkit-slider-thumb]:mt-[-3px] [&::-webkit-slider-thumb]:size-2.5 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:bg-white"
						/>
						{#if onToggleDebug}
							<button
								type="button"
								class="pointer-events-auto {chrome} {iconButton} size-9 {showDebug
									? 'bg-white/16 text-white'
									: ''}"
								aria-label="播放器调试信息"
								aria-pressed={showDebug}
								onclick={onToggleDebug}
							>
								<Bug size={15} aria-hidden="true" />
							</button>
						{/if}
						{#if showFullscreenButton}
							<button
								type="button"
								class="pointer-events-auto {chrome} {iconButton} size-9"
								aria-label={fullscreen ? '退出全屏' : '全屏'}
								onclick={onToggleFullscreen}
							>
								{#if fullscreen}
									<ArrowsInSimple size={15} aria-hidden="true" />
								{:else}
									<ArrowsOutSimple size={15} aria-hidden="true" />
								{/if}
							</button>
						{/if}
					</div>
				</div>
			</div>
		</div>
	{:else}
		<!-- Top chrome while playing: floating capsules, not a full-width bar. -->
		<header class="pointer-events-none absolute inset-x-0 top-0 flex items-start gap-2 p-3">
			<button
				type="button"
				class="pointer-events-auto {chrome} {iconButton} size-11"
				aria-label="返回"
				onclick={() => onReturn?.()}
			>
				<CaretLeft size={19} weight="bold" aria-hidden="true" />
			</button>

			{#if title && hudVisible}
				<div
					class="{chrome} pointer-events-auto mx-auto flex max-w-[26rem] min-w-0 flex-col items-center rounded-full px-4 py-1.5"
				>
					<p class="w-full truncate text-center text-[12.5px] font-semibold text-white">{title}</p>
					{#if metaLine}
						<p class="w-full truncate text-center text-[11px] text-white/70">
							{metaLine}
						</p>
					{/if}
				</div>
			{/if}

			<div class="pointer-events-auto ml-auto flex items-center gap-2">
				{#if hasEpisodes}
					<button
						type="button"
						class="{chrome} {iconButton} size-11"
						aria-label="选集"
						aria-haspopup="dialog"
						onclick={() => onOpenEpisodes?.()}
					>
						<ListDashes size={20} weight="bold" aria-hidden="true" />
					</button>
				{/if}
				<button
					type="button"
					class="{chrome} {iconButton} size-11"
					aria-label="播放设置"
					aria-haspopup="dialog"
					onclick={() => onOpenSettings?.()}
				>
					<Sliders size={20} weight="bold" aria-hidden="true" />
				</button>
			</div>
		</header>

		<!-- Compact transport panel. -->
		<div class="pointer-events-none absolute inset-x-0 bottom-0 p-3">
			<div class="{chrome} pointer-events-auto rounded-[16px] px-3 pt-2.5 pb-2">
				<div class="flex items-center gap-2.5">
					<span class="tnum w-10 shrink-0 text-[11px] font-medium text-white/70">
						{formatDuration(shownTime)}
					</span>
					{@render scrubber(true)}
					<span class="tnum w-10 shrink-0 text-right text-[11px] font-medium text-white/70">
						{duration > 0 ? `-${formatDuration(remaining)}` : '--:--'}
					</span>
				</div>

				<div class="mt-1.5 flex items-center gap-1">
					<button
						type="button"
						class="press grid size-9 place-items-center rounded-full bg-accent text-accent-label transition-[filter] hover:brightness-105"
						aria-label={playing ? '暂停' : '播放'}
						onclick={onTogglePlay}
					>
						{#if playing}
							<Pause size={15} weight="fill" aria-hidden="true" />
						{:else}
							<Play size={15} weight="fill" class="ml-0.5" aria-hidden="true" />
						{/if}
					</button>

					<button
						type="button"
						class="{iconButton} size-9"
						aria-label="快退 10 秒"
						title="快退 10 秒（←）"
						onclick={() => onSeekRelative?.(-10)}
					>
						<span class="flex flex-col items-center gap-[2px]">
							<ArrowCounterClockwise size={14} weight="bold" aria-hidden="true" />
							<span class="text-[6.5px] leading-none font-bold">10</span>
						</span>
					</button>
					<button
						type="button"
						class="{iconButton} size-9"
						aria-label="快进 10 秒"
						title="快进 10 秒（→）"
						onclick={() => onSeekRelative?.(10)}
					>
						<span class="flex flex-col items-center gap-[2px]">
							<ArrowClockwise size={14} weight="bold" aria-hidden="true" />
							<span class="text-[6.5px] leading-none font-bold">10</span>
						</span>
					</button>

					<div class="ml-1 flex items-center gap-1">
						<button
							type="button"
							class="{iconButton} size-9"
							aria-label={muted ? '取消静音' : '静音'}
							onclick={onToggleMute}
						>
							{#if muted || volume === 0}
								<SpeakerSlash size={15} aria-hidden="true" />
							{:else}
								<SpeakerHigh size={15} aria-hidden="true" />
							{/if}
						</button>
						<input
							type="range"
							aria-label="音量"
							min="0"
							max="1"
							step="0.01"
							value={muted ? 0 : volume}
							oninput={(event) => onVolumeChange(parseFloat(event.currentTarget.value))}
							class="hidden h-6 w-20 cursor-pointer appearance-none bg-transparent outline-none sm:block
								[&::-moz-range-thumb]:size-2.5 [&::-moz-range-thumb]:appearance-none [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border-0 [&::-moz-range-thumb]:bg-white
								[&::-moz-range-track]:h-1 [&::-moz-range-track]:rounded-full [&::-moz-range-track]:bg-white/28
								[&::-webkit-slider-runnable-track]:h-1 [&::-webkit-slider-runnable-track]:rounded-full [&::-webkit-slider-runnable-track]:bg-white/28
								[&::-webkit-slider-thumb]:mt-[-3px] [&::-webkit-slider-thumb]:size-2.5 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:bg-white"
						/>
					</div>

					<div class="ml-auto flex items-center gap-1">
						{#if onToggleDebug}
							<button
								type="button"
								class="{iconButton} size-9 {showDebug
									? 'bg-white/16 text-white'
									: 'hidden sm:grid'}"
								aria-label="播放器调试信息"
								aria-pressed={showDebug}
								onclick={onToggleDebug}
							>
								<Bug size={15} aria-hidden="true" />
							</button>
						{/if}
						{#if showFullscreenButton}
							<button
								type="button"
								class="{iconButton} size-9"
								aria-label={fullscreen ? '退出全屏' : '全屏'}
								onclick={onToggleFullscreen}
							>
								{#if fullscreen}
									<ArrowsInSimple size={14} aria-hidden="true" />
								{:else}
									<ArrowsOutSimple size={14} aria-hidden="true" />
								{/if}
							</button>
						{/if}
					</div>
				</div>
			</div>
		</div>
	{/if}

	{#if showDebug}
		<div
			class="{chrome} pointer-events-auto absolute top-14 right-3 z-50 max-h-[min(70dvh,28rem)] w-[19rem] overflow-y-auto overscroll-contain rounded-[14px] p-3"
			role="region"
			aria-label="播放器调试"
		>
			<div class="mb-2 flex items-center justify-between">
				<span class="text-[12px] font-semibold text-white">预加载</span>
				<button
					class="press grid size-6 place-items-center rounded-full text-white/70 hover:bg-white/12 hover:text-white"
					aria-label="关闭调试信息"
					onclick={onToggleDebug}
				>
					<X size={11} weight="bold" aria-hidden="true" />
				</button>
			</div>

			<div class="mb-2 space-y-1 text-[11.5px] text-white/70">
				<div class="flex justify-between">
					<span>线程</span><span class="tnum text-white/90">{workerCount}</span>
				</div>
				<div class="flex justify-between">
					<span>已缓存片段</span><span class="tnum text-white/90">{cacheStats?.count ?? 0}</span>
				</div>
				<div class="flex justify-between">
					<span>缓存占用</span><span class="tnum text-white/90">
						{cacheStats ? formatBytes(cacheStats.bytes) : '0 B'}
					</span>
				</div>
			</div>

			<div class="mb-2 flex gap-1.5">
				<button
					class="press h-7 flex-1 rounded-[7px] bg-white/10 text-[11.5px] font-medium text-white hover:bg-white/16"
					onclick={onUpdateCacheStats}
				>
					刷新
				</button>
				<button
					class="press h-7 flex-1 rounded-[7px] bg-white/10 text-[11.5px] font-medium text-white hover:bg-white/16"
					onclick={onStopPreloader}
				>
					停止
				</button>
			</div>

			<div class="mb-2 flex flex-wrap gap-1.5">
				{#each [4, 6, 8, 12] as count (count)}
					<button
						class="press h-7 w-8 rounded-[7px] text-[11.5px] font-medium {workerCount === count
							? 'bg-accent text-accent-label'
							: 'bg-white/10 text-white/75 hover:bg-white/16 hover:text-white'}"
						onclick={() => onSetWorkerCount?.(count)}
					>
						{count}
					</button>
				{/each}
			</div>

			{#if logs.length > 0}
				<div
					class="selectable max-h-28 overflow-y-auto overscroll-contain rounded-[7px] bg-black/40 p-1.5 font-mono text-[10.5px] leading-relaxed"
				>
					{#each logs.slice(-20) as log (log.timestamp + log.message)}
						<div
							class={log.type === 'error'
								? 'text-bad'
								: log.type === 'warn'
									? 'text-warn'
									: 'text-white/70'}
						>
							<span class="text-white/35">
								{new Date(log.timestamp).toLocaleTimeString('zh-CN', {
									hour12: false
								})}
							</span>
							<span class="ml-1.5">{log.message}</span>
						</div>
					{/each}
				</div>
			{:else}
				<p class="rounded-[7px] bg-black/30 p-2 text-[11px] text-white/50">暂无日志</p>
			{/if}
		</div>
	{/if}
</div>

{#snippet scrubber(compact: boolean)}
	<div
		bind:this={barEl}
		class="group pointer-events-auto relative flex-1 {compact ? 'h-6' : 'h-7'}"
		role="presentation"
		onpointermove={handleBarMove}
		onpointerleave={clearHover}
	>
		<div
			class="pointer-events-none absolute inset-x-0 top-1/2 -translate-y-1/2 rounded-full bg-white/22 {compact
				? 'h-1'
				: 'h-[3px]'}"
		></div>
		<div
			class="pointer-events-none absolute top-1/2 left-0 max-w-full -translate-y-1/2 rounded-full bg-white/38 {compact
				? 'h-1'
				: 'h-[3px]'}"
			style="width: {bufferedPct}%"
		></div>
		<div
			class="pointer-events-none absolute top-1/2 left-0 max-w-full -translate-y-1/2 rounded-full bg-accent {compact
				? 'h-1'
				: 'h-[3px]'}"
			style="width: {playedPct}%"
		></div>
		<div
			class="pointer-events-none absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-[0_1px_6px_rgba(0,0,0,0.6)] transition-[opacity,scale] duration-(--dur-2) {dragging
				? 'scale-110 opacity-100'
				: 'scale-100 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100'}"
			style="left: {playedPct}%"
		></div>
		<input
			type="range"
			aria-label="播放进度"
			min="0"
			max={duration > 0 ? duration : 100}
			step="0.1"
			value={shownTime}
			disabled={duration <= 0}
			oninput={(event) => handleScrub(parseFloat(event.currentTarget.value))}
			onpointerdown={handleScrubStart}
			onpointerup={handleScrubEnd}
			onpointercancel={handleScrubEnd}
			onkeyup={handleScrubEnd}
			onblur={handleScrubEnd}
			class="absolute inset-0 h-full w-full cursor-pointer appearance-none bg-transparent opacity-0 disabled:cursor-default"
		/>
		{#if hoverTime !== null && !dragging}
			<div
				class="tnum pointer-events-none absolute bottom-full mb-1.5 -translate-x-1/2 rounded-[6px] border border-white/12 bg-[var(--player-chrome)] px-1.5 py-0.5 text-[10.5px] font-medium text-white shadow-float backdrop-blur-md"
				style="left: clamp(2rem, {duration > 0
					? (hoverTime / duration) * 100
					: 0}%, calc(100% - 2rem))"
			>
				{formatDuration(hoverTime)}
			</div>
		{/if}
	</div>
{/snippet}
