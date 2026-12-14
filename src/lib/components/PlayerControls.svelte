<script lang="ts">
	import {
		ArrowClockwise,
		ArrowCounterClockwise,
		ArrowsInSimple,
		ArrowsOutSimple,
		Bug,
		CaretLeft,
		Check,
		DownloadSimple,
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
	import { MORPH } from '#lib/utils/morph';
	import { formatBytes } from '#lib/utils/format';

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
		/** The line failed: the chrome still belongs on screen (线路, retry, 返回),
		 *  but the paused curtain would put a title card over the failure message. */
		errored?: boolean;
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
		/** Kept small: the player offers one download per episode, no queue UI. */
		onDownload?: () => void;
		downloadStarted?: boolean;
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
		errored = false,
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
		onDownload,
		downloadStarted = false,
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
	const hudVisible = $derived(showControls && (ready || errored) && !showSettings);
	/*
	 * The two overlays are never swapped: both stay mounted and cross-fade, so
	 * pausing is a dissolve, not a repaint. The compact chrome steps outwards
	 * while the curtain rises, which reads as one continuous move.
	 */
	const curtainShown = $derived(paused && ready && !errored);

	/*
	 * The play button and the scrubber are not two controls that cross-fade, they
	 * are *the same* controls in two places: the compact panel's corner button
	 * becomes the curtain's transport, the panel's rail becomes the curtain's
	 * rail. Both copies stay mounted for their layers, so the incoming one can
	 * fly out of the outgoing one's box (FLIP) while everything else dissolves.
	 */
	let playCompact = $state<HTMLButtonElement | null>(null);
	let playCurtain = $state<HTMLButtonElement | null>(null);
	let railCompact = $state<HTMLElement | null>(null);
	let railCurtain = $state<HTMLElement | null>(null);

	function flip(from: HTMLElement | null, to: HTMLElement | null, duration: number) {
		if (!from || !to) return;
		if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		const a = from.getBoundingClientRect();
		const b = to.getBoundingClientRect();
		if (a.width < 1 || b.width < 1) return;
		const dx = a.left - b.left;
		const dy = a.top - b.top;
		const sx = a.width / b.width;
		const sy = a.height / b.height;
		for (const running of to.getAnimations()) running.cancel();
		to.animate(
			[
				{
					transform: `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`,
					opacity: 0.35
				},
				{ transform: 'none', opacity: 1 }
			],
			{ duration, easing: 'cubic-bezier(0.32, 0.72, 0, 1)', composite: 'replace' }
		);
	}

	let lastCurtain: boolean | null = null;
	$effect(() => {
		const shown = curtainShown;
		/* Wait for both layers to be laid out before the first comparison. */
		if (lastCurtain === null) {
			lastCurtain = shown;
			return;
		}
		if (lastCurtain === shown) return;
		lastCurtain = shown;
		const [outPlay, inPlay, outRail, inRail] = shown
			? [playCompact, playCurtain, railCompact, railCurtain]
			: [playCurtain, playCompact, railCurtain, railCompact];
		flip(outPlay, inPlay, 420);
		flip(outRail, inRail, 440);
	});

	/*
	 * Over the film the chrome is light: a scrim carries everything and each
	 * control is only itself — a glyph, a label, one amber play. Plates were
	 * covering the picture, so nothing floats in a box any more; the target is
	 * still 36px on a mouse and 44px under a finger, which costs nothing now that
	 * the target is invisible.
	 */
	const chrome = 'player-chrome bg-[var(--player-chrome)]';
	const icon = 'size-4 pointer-coarse:size-[18px]';
	const chip =
		'press pointer-events-auto grid size-9 place-items-center rounded-full text-white/80 drop-shadow-[0_1px_4px_rgba(0,0,0,0.55)] transition-colors hover:bg-white/14 hover:text-white pointer-coarse:size-11';
	const pill =
		'press pointer-events-auto inline-flex h-9 items-center gap-1.5 rounded-full px-3.5 text-[12.5px] font-semibold text-white/85 transition-colors hover:bg-white/14 hover:text-white pointer-coarse:h-11 pointer-coarse:px-4';
	const playButton =
		'press pointer-events-auto grid size-9 place-items-center rounded-full bg-accent text-accent-label shadow-float transition-[filter] hover:brightness-105 pointer-coarse:size-11';
	const surfaceButton =
		'tap press pointer-events-auto grid size-7 place-items-center rounded-full text-white/70 transition-colors hover:bg-white/12 hover:text-white';

	/*
	 * Names for the pause transition. Only the layer that is on screen carries
	 * them: two elements may never hold one name at once, and the swap happens
	 * inside the transition, so the old snapshot names the compact button and the
	 * new one names the curtain's.
	 */
	const playName = $derived(curtainShown ? MORPH.play : '');
	const compactPlayName = $derived(curtainShown ? '' : MORPH.play);
	const railName = $derived(curtainShown ? MORPH.rail : '');
	const compactRailName = $derived(curtainShown ? '' : MORPH.rail);
</script>

<div
	class="player-hud pointer-events-none absolute inset-0 z-50 transition-opacity duration-300 {hudVisible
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

		It is never unmounted. The playing chrome below stays mounted as well, so
		pausing cross-fades the two instead of repainting: the scrim and the copy
		rise while the compact controls step outwards, and resuming plays it back.
	-->
	<div
		class="curtain pointer-events-none absolute inset-0"
		data-shown={curtainShown}
		aria-hidden={!curtainShown}
		inert={!curtainShown}
	>
		<!--
			The curtain darkens the lower half only. A full-frame tint would dim the
			whole picture the moment the film stops, which is a lot to pay for a
			title and a scrubber.
		-->
		<div
			class="absolute inset-x-0 bottom-0 h-[72%] bg-linear-to-t from-black/92 via-black/48 to-transparent"
			aria-hidden="true"
		></div>
		<div
			class="absolute inset-x-0 top-0 h-24 bg-linear-to-b from-black/55 to-transparent"
			aria-hidden="true"
		></div>

		<div class="curtain-copy absolute inset-x-0 bottom-0 z-10">
			{#if title}
				<div class="max-w-[min(48rem,86vw)]">
					<h1
						class="text-shadow-hero text-[clamp(1.75rem,4.4vw,3.5rem)] leading-[1.04] font-bold tracking-[-0.025em] text-balance text-white"
						style:view-transition-name={MORPH.title}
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
					style:view-transition-name={playName}
					bind:this={playCurtain}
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
			<div
				class="mt-6 flex items-center gap-3"
				style:view-transition-name={railName}
				bind:this={railCurtain}
			>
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
				{#if onDownload}
					<!-- One chip, one question: which episodes. The tick only says the
					     episode on screen is already queued. -->
					<button type="button" class={pill} onclick={onDownload}>
						{#if downloadStarted}
							<Check size={14} weight="bold" class="text-accent" aria-hidden="true" />
						{:else}
							<DownloadSimple size={14} weight="bold" aria-hidden="true" />
						{/if}
						下载
					</button>
				{/if}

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

	<!-- Playing chrome: a scrim and its controls, no plates. Cross-faded with
	     the curtain above, never swapped. -->
	<div
		class="chrome-layer absolute inset-0"
		data-shown={!curtainShown}
		aria-hidden={curtainShown}
		inert={curtainShown}
	>
		<div class="chrome-scrim chrome-scrim-top" aria-hidden="true"></div>
		<div class="chrome-scrim chrome-scrim-bottom" aria-hidden="true"></div>

		<header
			class="chrome-top edge-x edge-top pointer-events-none absolute inset-x-0 top-0 z-10 flex items-center gap-2"
		>
			<!--
				The title is centred on the window, not on the space left over by two
				unequal button groups, and it never eats a play/pause tap. It reads on
				the scrim alone, so it no longer needs a pill of its own.
			-->
			{#if title && hudVisible}
				<div
					class="pointer-events-none absolute inset-x-0 top-[max(0.75rem,var(--safe-top),var(--corner-safe))] mx-auto flex w-fit max-w-[min(30rem,calc(100%_-_13rem))] items-center gap-2"
				>
					<p class="text-shadow-hero min-w-0 truncate text-[12.5px] font-semibold text-white">
						{title}
					</p>
					{#if metaLine}
						<span class="size-1 shrink-0 rounded-full bg-white/35" aria-hidden="true"></span>
						<p class="text-shadow-hero min-w-0 truncate text-[11.5px] text-white/62">
							{metaLine}
						</p>
					{/if}
				</div>
			{/if}

			<!--
				One control, not three. 选集 and 下载 both live inside the settings
				sheet (it already lists 线路 and 选集), so a row of chips here would
				only repeat the same panel three times.
			-->
			<div class="pointer-events-auto ml-auto flex items-center gap-2">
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

		<!--
			One bar. On a tablet or a desktop every control is on that line: play,
			±10, the rail, then sound and fullscreen. The rail drops to its own line
			only when the window is too narrow to hold it, because a 60px scrubber is
			worse than a second row.
		-->
		<div class="chrome-bottom edge-x edge-bottom pointer-events-none absolute inset-x-0 bottom-0">
			<div
				class="pointer-events-auto flex w-full flex-wrap items-center gap-x-2 gap-y-2 sm:gap-x-2.5"
			>
				<button
					type="button"
					class={playButton}
					style:view-transition-name={compactPlayName}
					bind:this={playCompact}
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

				<div
					class="order-last flex basis-full items-center gap-2 sm:order-none sm:min-w-0 sm:flex-1 sm:basis-0"
					style:view-transition-name={compactRailName}
					bind:this={railCompact}
				>
					<span class="text-shadow-hero tnum w-12 shrink-0 text-[11px] font-medium text-white/80">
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
					<span
						class="text-shadow-hero tnum w-12 shrink-0 text-right text-[11px] font-medium text-white/80"
					>
						{duration > 0 ? `-${formatDuration(remaining)}` : '--:--'}
					</span>
				</div>

				<div class="ml-auto flex items-center gap-1.5 sm:ml-0">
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
	<!--
		The back chip lives outside both layers: it is in the same place in both
		states, so cross-fading it would only make it flicker.
	-->
	<div class="edge-x edge-top pointer-events-none absolute inset-x-0 top-0 z-20">
		<button type="button" class={chip} aria-label="返回" onclick={() => onReturn?.()}>
			<CaretLeft class={icon} weight="bold" aria-hidden="true" />
		</button>
	</div>

	{#if showDebug}
		<div
			class="{chrome} pointer-events-auto absolute z-50 max-h-[min(70dvh,28rem)] w-[19rem] overflow-y-auto overscroll-contain rounded-[16px] p-3"
			style="top: max(4rem, calc(var(--safe-top) + 3.25rem)); right: max(0.75rem, var(--safe-right), var(--corner-safe));"
			role="region"
			aria-label="播放器调试"
		>
			<div class="mb-2 flex items-center justify-between">
				<span class="text-[12.5px] font-semibold text-white">预加载</span>
				<button
					type="button"
					class={surfaceButton}
					aria-label="关闭调试信息"
					onclick={onToggleDebug}
				>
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
					type="button"
					class="press h-7 flex-1 rounded-full bg-white/10 text-footnote font-medium text-white/85 hover:bg-white/16 hover:text-white"
					onclick={onUpdateCacheStats}
				>
					刷新
				</button>
				<button
					type="button"
					class="press h-7 flex-1 rounded-full bg-white/10 text-footnote font-medium text-white/85 hover:bg-white/16 hover:text-white"
					onclick={onStopPreloader}
				>
					停止
				</button>
			</div>

			<div class="mb-2 flex flex-wrap gap-1.5" role="group" aria-label="预加载线程数">
				{#each [4, 6, 8, 12] as count (count)}
					<button
						type="button"
						aria-pressed={workerCount === count}
						class="press h-7 flex-1 rounded-full text-footnote font-medium {workerCount === count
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
					class="selectable max-h-28 overflow-y-auto overscroll-contain rounded-[10px] bg-black/45 p-2 font-mono text-[10.5px] leading-relaxed"
				>
					{#each logs.slice(-20) as log (log.timestamp + log.message)}
						<div
							class={log.type === 'error'
								? 'text-bad-text'
								: log.type === 'warn'
									? 'text-warn'
									: 'text-white/80'}
						>
							<span class="text-white/60">
								{new Date(log.timestamp).toLocaleTimeString('zh-CN', {
									hour12: false
								})}
							</span>
							<span class="ml-1.5">{log.message}</span>
						</div>
					{/each}
				</div>
			{:else}
				<p class="rounded-[10px] bg-black/30 p-2 text-footnote text-white/65">暂无日志</p>
			{/if}
		</div>
	{/if}
</div>

<style>
	/*
	 * Landscape is the screen the player actually runs in, so every layer keeps
	 * out of the display cutout, the rounded corner arc and — when the bars are
	 * back — the system bars. The player hides the bars, but the cutout and the
	 * corner radius keep reporting, and a corner arc cuts a control just as
	 * surely in fullscreen as it does the tab bar.
	 */
	/* One inset for every layer over the film: the back glyph, the bar and the
	   curtain copy share it, so the rail does not shift sideways when the film
	   stops. */
	.edge-x {
		padding-left: max(clamp(1rem, 4.5vw, 3.5rem), var(--safe-left), var(--corner-safe));
		padding-right: max(clamp(1rem, 4.5vw, 3.5rem), var(--safe-right), var(--corner-safe));
	}

	.edge-top {
		padding-top: max(0.75rem, var(--safe-top), var(--corner-safe));
	}

	.edge-bottom {
		padding-bottom: max(0.75rem, var(--safe-bottom), var(--corner-safe));
	}

	.curtain-copy {
		padding-left: max(clamp(1rem, 4.5vw, 3.5rem), var(--safe-left), var(--corner-safe));
		padding-right: max(clamp(1rem, 4.5vw, 3.5rem), var(--safe-right), var(--corner-safe));
		padding-bottom: max(1.25rem, var(--safe-bottom), var(--corner-safe));
	}

	/*
	 * Pause ⇄ play is a dissolve between two layers that are both already
	 * mounted: the scrim and the copy rise together while the compact chrome
	 * steps outwards, and nothing changes size. Resuming plays it backwards, so
	 * the film is never covered by a second, differently-shaped overlay.
	 */
	.curtain {
		opacity: 0;
		transition: opacity 320ms var(--ease-out);
	}

	.curtain[data-shown='true'] {
		opacity: 1;
	}

	.curtain-copy {
		opacity: 0;
		translate: 0 14px;
		transition:
			opacity 260ms var(--ease-out),
			translate 460ms var(--ease-standard);
	}

	.curtain[data-shown='true'] .curtain-copy {
		opacity: 1;
		translate: 0 0;
		transition-delay: 60ms;
	}

	.chrome-layer {
		opacity: 0;
		transition: opacity 240ms var(--ease-out);
	}

	.chrome-layer[data-shown='true'] {
		opacity: 1;
		transition-delay: 90ms;
	}

	.chrome-top,
	.chrome-bottom {
		transition: translate 320ms var(--ease-standard);
	}

	@media (prefers-reduced-motion: reduce) {
		.curtain-copy,
		.chrome-top,
		.chrome-bottom {
			translate: none;
			transition: opacity 150ms ease-out;
		}
	}

	/*
	 * The scrim is the only thing between the film and the controls. A plate used
	 * to carry the contrast and it also hid the picture; a gradient to nothing
	 * leaves the middle of the frame untouched.
	 */
	.chrome-scrim {
		position: absolute;
		inset-inline: 0;
		pointer-events: none;
	}

	.chrome-scrim-top {
		top: 0;
		height: 8rem;
		background: linear-gradient(
			to bottom,
			rgba(0, 0, 0, 0.74) 0%,
			rgba(0, 0, 0, 0.3) 45%,
			transparent 100%
		);
	}

	.chrome-scrim-bottom {
		bottom: 0;
		height: 8rem;
		background: linear-gradient(
			to top,
			rgba(0, 0, 0, 0.92) 0%,
			rgba(0, 0, 0, 0.7) 34%,
			rgba(0, 0, 0, 0.28) 72%,
			transparent 100%
		);
	}

	.chrome-layer[data-shown='false'] .chrome-top {
		translate: 0 -10px;
	}

	.chrome-layer[data-shown='false'] .chrome-bottom {
		translate: 0 10px;
	}
</style>
