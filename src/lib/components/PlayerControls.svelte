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
	import PlayerSlider from './PlayerSlider.svelte';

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

	/* Scrubbing previews locally; the player commits once on release. */
	let previewTime = $state<number | null>(null);

	const shownTime = $derived(previewTime ?? currentTime);
	const remaining = $derived(duration > 0 ? Math.max(0, duration - shownTime) : 0);
	const paused = $derived(!playing);
	const hasEpisodes = $derived(episodeCount > 0);
	const metaLine = $derived([sourceName, episodeLabel].filter(Boolean).join(' · '));
	const hudVisible = $derived(showControls && ready && !showSettings);

	/*
	 * One chrome language for every control over the film: the same player
	 * material, the same 36px chip on a mouse and 44px under a finger, the same
	 * fully rounded pills with a 12.5px/600 label and bold Phosphor glyphs.
	 */
	const chrome = 'player-chrome bg-[var(--player-chrome)]';
	const icon = 'size-4 pointer-coarse:size-[18px]';
	const chip =
		'press pointer-events-auto grid size-9 place-items-center rounded-full text-white/85 transition-colors hover:bg-white/14 hover:text-white pointer-coarse:size-11 ' +
		chrome;
	const pill =
		'press pointer-events-auto inline-flex h-9 items-center gap-1.5 rounded-full px-3.5 text-[12.5px] font-semibold text-white/90 transition-colors hover:bg-white/14 hover:text-white pointer-coarse:h-11 pointer-coarse:px-4 ' +
		chrome;
	const playButton =
		'press pointer-events-auto grid size-9 place-items-center rounded-full bg-accent text-accent-label shadow-float transition-[filter] hover:brightness-105 pointer-coarse:size-11';
	const surfaceButton =
		'tap press pointer-events-auto grid size-7 place-items-center rounded-full text-white/70 transition-colors hover:bg-white/12 hover:text-white';

	function formatBytes(bytes: number): string {
		if (bytes < 1024) return `${bytes} B`;
		if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
		if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
		return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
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

			<div class="absolute inset-x-0 top-0 z-20 p-3">
				<button type="button" class={chip} aria-label="返回" onclick={() => onReturn?.()}>
					<CaretLeft class={icon} weight="bold" aria-hidden="true" />
				</button>
			</div>

			<div class="relative z-10 px-[clamp(1rem,4.5vw,3.5rem)] pb-[max(1.25rem,var(--safe-bottom))]">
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
				<div class="mt-5 flex items-center gap-3">
					<button
						type="button"
						class={chip}
						aria-label="快退 10 秒"
						title="快退 10 秒（←）"
						onclick={() => onSeekRelative?.(-10)}
					>
						<span class="flex flex-col items-center gap-0.5">
							<ArrowCounterClockwise class={icon} weight="bold" aria-hidden="true" />
							<span class="tnum text-[8px] leading-none font-bold">10</span>
						</span>
					</button>

					<button
						type="button"
						class="press pointer-events-auto grid size-14 place-items-center rounded-full bg-accent text-accent-label shadow-float transition-[filter] hover:brightness-105"
						aria-label={playing ? '暂停' : '播放'}
						onclick={onTogglePlay}
					>
						{#if playing}
							<Pause size={20} weight="fill" aria-hidden="true" />
						{:else}
							<Play size={20} weight="fill" class="ml-0.5" aria-hidden="true" />
						{/if}
					</button>

					<button
						type="button"
						class={chip}
						aria-label="快进 10 秒"
						title="快进 10 秒（→）"
						onclick={() => onSeekRelative?.(10)}
					>
						<span class="flex flex-col items-center gap-0.5">
							<ArrowClockwise class={icon} weight="bold" aria-hidden="true" />
							<span class="tnum text-[8px] leading-none font-bold">10</span>
						</span>
					</button>
				</div>

				<!-- Scrubber: the same row as the compact panel, scaled to the curtain. -->
				<div class="mt-6 flex items-center gap-3">
					<span class="tnum w-12 shrink-0 text-[11px] font-medium text-white/72">
						{formatDuration(shownTime)}
					</span>
					<PlayerSlider
						value={shownTime}
						max={duration}
						{buffered}
						label="播放进度"
						valueText="{formatDuration(shownTime)} / {formatDuration(duration)}"
						formatTime={formatDuration}
						onPreview={(value) => (previewTime = value)}
						onCommit={onSeek}
						class="min-w-0 flex-1"
					/>
					<span class="tnum w-12 shrink-0 text-right text-[11px] font-medium text-white/72">
						{duration > 0 ? formatDuration(duration) : '--:--'}
					</span>
				</div>

				<!-- What Netflix puts in More Info / Episodes, using our own actions. -->
				<div class="mt-4 flex flex-wrap items-center gap-2">
					{#if hasEpisodes}
						<button type="button" class={pill} onclick={() => onOpenEpisodes?.()}>
							<ListDashes size={14} weight="bold" aria-hidden="true" />
							选集
						</button>
					{/if}
					<button type="button" class={pill} onclick={() => onOpenSettings?.()}>
						<Sliders size={14} weight="bold" aria-hidden="true" />
						播放设置
					</button>

					<div class="ml-auto flex items-center gap-1.5">
						<button
							type="button"
							class={chip}
							aria-label={muted ? '取消静音' : '静音'}
							onclick={onToggleMute}
						>
							{#if muted || volume === 0}
								<SpeakerSlash class={icon} weight="bold" aria-hidden="true" />
							{:else}
								<SpeakerHigh class={icon} weight="bold" aria-hidden="true" />
							{/if}
						</button>
						<div class="hidden w-20 shrink-0 sm:block">
							<PlayerSlider
								value={muted ? 0 : volume}
								max={1}
								label="音量"
								variant="volume"
								keyStep={0.05}
								keyStepShift={0.1}
								onInput={onVolumeChange}
								onCommit={onVolumeChange}
								class="w-full"
							/>
						</div>
						{#if onToggleDebug}
							<button
								type="button"
								class="{chip} {showDebug ? 'bg-white/16 text-white' : 'hidden sm:grid'}"
								aria-label="播放器调试信息"
								aria-pressed={showDebug}
								onclick={onToggleDebug}
							>
								<Bug class={icon} weight="bold" aria-hidden="true" />
							</button>
						{/if}
						{#if showFullscreenButton}
							<button
								type="button"
								class={chip}
								aria-label={fullscreen ? '退出全屏' : '全屏'}
								onclick={onToggleFullscreen}
							>
								{#if fullscreen}
									<ArrowsInSimple class={icon} weight="bold" aria-hidden="true" />
								{:else}
									<ArrowsOutSimple class={icon} weight="bold" aria-hidden="true" />
								{/if}
							</button>
						{/if}
					</div>
				</div>
			</div>
		</div>
	{:else}
		<!-- Top chrome while playing: floating capsules, not a full-width bar. -->
		<header class="pointer-events-none absolute inset-x-0 top-0 z-10 flex items-start gap-2 p-3">
			<button type="button" class={chip} aria-label="返回" onclick={() => onReturn?.()}>
				<CaretLeft class={icon} weight="bold" aria-hidden="true" />
			</button>

			<!--
				The title pill is centred on the window, not on the space left over
				by two unequal button groups, and it never eats a play/pause tap.
			-->
			{#if title && hudVisible}
				<div
					class="{chrome} pointer-events-none absolute inset-x-0 top-3 mx-auto flex h-9 w-fit max-w-[min(26rem,calc(100%_-_14rem))] items-center gap-2 rounded-full px-4 pointer-coarse:h-11"
				>
					<p class="min-w-0 truncate text-[12.5px] font-semibold text-white">{title}</p>
					{#if metaLine}
						<span class="size-1 shrink-0 rounded-full bg-white/30" aria-hidden="true"></span>
						<p class="min-w-0 truncate text-[11.5px] text-white/72">{metaLine}</p>
					{/if}
				</div>
			{/if}

			<div class="pointer-events-auto ml-auto flex items-center gap-2">
				{#if hasEpisodes}
					<button
						type="button"
						class={chip}
						aria-label="选集"
						aria-haspopup="dialog"
						onclick={() => onOpenEpisodes?.()}
					>
						<ListDashes class={icon} weight="bold" aria-hidden="true" />
					</button>
				{/if}
				<button
					type="button"
					class={chip}
					aria-label="播放设置"
					aria-haspopup="dialog"
					onclick={() => onOpenSettings?.()}
				>
					<Sliders class={icon} weight="bold" aria-hidden="true" />
				</button>
			</div>
		</header>

		<!-- Compact transport panel: timecodes, scrubber, transport. -->
		<div class="pointer-events-none absolute inset-x-0 bottom-0 p-3">
			<div
				class="{chrome} pointer-events-auto mx-auto w-full max-w-[46rem] rounded-[16px] px-3 pt-3 pb-2"
			>
				<div class="flex items-center gap-3">
					<span class="tnum w-12 shrink-0 text-[11px] font-medium text-white/72">
						{formatDuration(shownTime)}
					</span>
					<PlayerSlider
						value={shownTime}
						max={duration}
						{buffered}
						label="播放进度"
						valueText="{formatDuration(shownTime)} / {formatDuration(duration)}"
						formatTime={formatDuration}
						onPreview={(value) => (previewTime = value)}
						onCommit={onSeek}
						class="min-w-0 flex-1"
					/>
					<span class="tnum w-12 shrink-0 text-right text-[11px] font-medium text-white/72">
						{duration > 0 ? `-${formatDuration(remaining)}` : '--:--'}
					</span>
				</div>

				<div class="mt-1 flex items-center gap-1.5">
					<button
						type="button"
						class={playButton}
						aria-label={playing ? '暂停' : '播放'}
						onclick={onTogglePlay}
					>
						{#if playing}
							<Pause size={17} weight="fill" aria-hidden="true" />
						{:else}
							<Play size={17} weight="fill" class="ml-0.5" aria-hidden="true" />
						{/if}
					</button>

					<button
						type="button"
						class={chip}
						aria-label="快退 10 秒"
						title="快退 10 秒（←）"
						onclick={() => onSeekRelative?.(-10)}
					>
						<span class="flex flex-col items-center gap-0.5">
							<ArrowCounterClockwise class={icon} weight="bold" aria-hidden="true" />
							<span class="tnum text-[8px] leading-none font-bold">10</span>
						</span>
					</button>
					<button
						type="button"
						class={chip}
						aria-label="快进 10 秒"
						title="快进 10 秒（→）"
						onclick={() => onSeekRelative?.(10)}
					>
						<span class="flex flex-col items-center gap-0.5">
							<ArrowClockwise class={icon} weight="bold" aria-hidden="true" />
							<span class="tnum text-[8px] leading-none font-bold">10</span>
						</span>
					</button>

					<div class="ml-1.5 flex items-center gap-1.5">
						<button
							type="button"
							class={chip}
							aria-label={muted ? '取消静音' : '静音'}
							onclick={onToggleMute}
						>
							{#if muted || volume === 0}
								<SpeakerSlash class={icon} weight="bold" aria-hidden="true" />
							{:else}
								<SpeakerHigh class={icon} weight="bold" aria-hidden="true" />
							{/if}
						</button>
						<div class="hidden w-20 shrink-0 sm:block">
							<PlayerSlider
								value={muted ? 0 : volume}
								max={1}
								label="音量"
								variant="volume"
								keyStep={0.05}
								keyStepShift={0.1}
								onInput={onVolumeChange}
								onCommit={onVolumeChange}
								class="w-full"
							/>
						</div>
					</div>

					<div class="ml-auto flex items-center gap-1.5">
						{#if onToggleDebug}
							<button
								type="button"
								class="{chip} {showDebug ? 'bg-white/16 text-white' : 'hidden sm:grid'}"
								aria-label="播放器调试信息"
								aria-pressed={showDebug}
								onclick={onToggleDebug}
							>
								<Bug class={icon} weight="bold" aria-hidden="true" />
							</button>
						{/if}
						{#if showFullscreenButton}
							<button
								type="button"
								class={chip}
								aria-label={fullscreen ? '退出全屏' : '全屏'}
								onclick={onToggleFullscreen}
							>
								{#if fullscreen}
									<ArrowsInSimple class={icon} weight="bold" aria-hidden="true" />
								{:else}
									<ArrowsOutSimple class={icon} weight="bold" aria-hidden="true" />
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
			class="{chrome} pointer-events-auto absolute top-16 right-3 z-50 max-h-[min(70dvh,28rem)] w-[19rem] overflow-y-auto overscroll-contain rounded-[16px] p-3"
			role="region"
			aria-label="播放器调试"
		>
			<div class="mb-2 flex items-center justify-between">
				<span class="text-[12.5px] font-semibold text-white">预加载</span>
				<button class={surfaceButton} aria-label="关闭调试信息" onclick={onToggleDebug}>
					<X size={12} weight="bold" aria-hidden="true" />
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
					class="press h-7 flex-1 rounded-full bg-white/10 text-[11.5px] font-medium text-white/85 hover:bg-white/16 hover:text-white"
					onclick={onUpdateCacheStats}
				>
					刷新
				</button>
				<button
					class="press h-7 flex-1 rounded-full bg-white/10 text-[11.5px] font-medium text-white/85 hover:bg-white/16 hover:text-white"
					onclick={onStopPreloader}
				>
					停止
				</button>
			</div>

			<div class="mb-2 flex flex-wrap gap-1.5">
				{#each [4, 6, 8, 12] as count (count)}
					<button
						class="press h-7 flex-1 rounded-full text-[11.5px] font-medium {workerCount === count
							? 'bg-accent text-accent-label'
							: 'bg-white/10 text-white/70 hover:bg-white/16 hover:text-white'}"
						onclick={() => onSetWorkerCount?.(count)}
					>
						{count}
					</button>
				{/each}
			</div>

			{#if logs.length > 0}
				<div
					class="selectable max-h-28 overflow-y-auto overscroll-contain rounded-[10px] bg-black/45 p-2 font-mono text-[10.5px] leading-relaxed"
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
				<p class="rounded-[10px] bg-black/30 p-2 text-[11px] text-white/50">暂无日志</p>
			{/if}
		</div>
	{/if}
</div>
