<script lang="ts">
	import { onMount, onDestroy } from 'svelte';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { ArrowClockwise, ArrowCounterClockwise, WarningCircle } from 'phosphor-svelte';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import type Hls from 'hls.js';
	import type {
		ErrorData,
		Loader,
		LoaderCallbacks,
		LoaderConfiguration,
		LoaderContext,
		LoaderStats
	} from 'hls.js';
	import type { HlsConfig } from 'hls.js';
	import PlayerControls from './PlayerControls.svelte';
	import PlayerSettingsPopup from './PlayerSettingsPopup.svelte';

	interface Episode {
		episode: string;
		url: string;
	}

	interface Props {
		src: string;
		type?: 'native' | 'hls';
		autoplay?: boolean;
		poster?: string;
		title?: string;
		initialPosition?: number;
		episodes?: Episode[];
		currentEpisodeIndex?: number;
		currentSourceIndex?: number;
		availableSources?: { source_code: string; source_name: string }[];
		showFullscreenButton?: boolean;
		onTimeUpdate?: (currentTime: number, duration: number) => void;
		onEnded?: () => void;
		onError?: (error: string) => void;
		onReady?: () => void;
		onEpisodeChange?: (episode: Episode, index: number) => void;
		onPlaybackRateChange?: (rate: number) => void;
		onReturn?: () => void;
		onSourceChange?: (source: { source_code: string; [key: string]: unknown }) => void;
	}

	let {
		src,
		type = 'native',
		autoplay = true,
		poster = '',
		title = '',
		initialPosition = 0,
		episodes = [],
		currentEpisodeIndex = 0,
		currentSourceIndex = 0,
		availableSources = [],
		showFullscreenButton = true,
		onTimeUpdate,
		onEnded,
		onError,
		onReady,
		onEpisodeChange,
		onPlaybackRateChange,
		onReturn,
		onSourceChange
	}: Props = $props();

	let videoEl: HTMLVideoElement;
	let containerEl: HTMLDivElement;
	let hls: Hls | null = null;

	let playing = $state(false);
	let currentTime = $state(0);
	let duration = $state(0);
	let volume = $state(1);
	let muted = $state(false);
	let fullscreen = $state(false);
	let showControls = $state(true);
	let controlsTimeout: ReturnType<typeof setTimeout>;
	let loading = $state(true);
	let error = $state<string | null>(null);
	let showPopup = $state(false);
	let popupSection = $state<'top' | 'episodes'>('top');
	let localPlaybackRate = $state(1);
	let buffered = $state(0);
	let waiting = $state(false);
	let seekFeedback = $state<{ delta: number; id: number } | null>(null);
	let positionRestored = false;
	let clickTimer: ReturnType<typeof setTimeout> | null = null;
	let feedbackTimer: ReturnType<typeof setTimeout> | null = null;
	let waitingTimer: ReturnType<typeof setTimeout> | null = null;

	const SPEED_OPTIONS = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;

	let isUnmounting = $state(false);
	let showDebug = $state(false);
	let cacheStats = $state<{ count: number; bytes: number } | null>(null);
	let workerCount = $state(settingsStore.preloaderWorkerCount);
	let debugLogs = $state<{ timestamp: number; message: string; type: 'log' | 'warn' | 'error' }[]>(
		[]
	);

	let currentInstanceId = $state(0);
	let nextInstanceId = $state(1);

	$effect(() => {
		if (!showDebug) return;

		const origLog = console.log;
		const origWarn = console.warn;
		const origError = console.error;

		const filter =
			() =>
			(message: unknown, ...args: unknown[]) => {
				const msg = typeof message === 'string' ? message : String(message);
				origLog(message, ...args);
				debugLogs = [
					...debugLogs,
					{
						timestamp: Date.now(),
						message: args.length > 0 ? `${msg} ${args.map((a) => String(a)).join(' ')}` : msg,
						type: 'log' as const
					}
				].slice(-100);
			};

		const filterWarn =
			() =>
			(message: unknown, ...args: unknown[]) => {
				const msg = typeof message === 'string' ? message : String(message);
				origWarn(message, ...args);
				debugLogs = [
					...debugLogs,
					{
						timestamp: Date.now(),
						message: args.length > 0 ? `${msg} ${args.map((a) => String(a)).join(' ')}` : msg,
						type: 'warn' as const
					}
				].slice(-100);
			};

		const filterError =
			() =>
			(message: unknown, ...args: unknown[]) => {
				const msg = typeof message === 'string' ? message : String(message);
				origError(message, ...args);
				debugLogs = [
					...debugLogs,
					{
						timestamp: Date.now(),
						message: args.length > 0 ? `${msg} ${args.map((a) => String(a)).join(' ')}` : msg,
						type: 'error' as const
					}
				].slice(-100);
			};

		console.log = filter();
		console.warn = filterWarn();
		console.error = filterError();

		return () => {
			console.log = origLog;
			console.warn = origWarn;
			console.error = origError;
		};
	});

	function showControlsTemporarily() {
		showControls = true;
		scheduleControlsHide();
	}

	function scheduleControlsHide() {
		clearTimeout(controlsTimeout);
		if (!videoEl || videoEl.paused || showPopup || showDebug) return;
		controlsTimeout = setTimeout(() => {
			if (!videoEl.paused && !showPopup && !showDebug) showControls = false;
		}, 3200);
	}

	function togglePlay() {
		if (!videoEl) return;
		if (videoEl.paused) {
			void videoEl.play().catch(() => {});
		} else {
			videoEl.pause();
		}
		showControlsTemporarily();
	}

	function clampTime(value: number): number {
		if (!Number.isFinite(value)) return 0;
		const max = duration > 0 ? duration : value;
		return Math.max(0, Math.min(max, value));
	}

	function seekTo(value: number) {
		if (!videoEl) return;
		videoEl.currentTime = clampTime(value);
		currentTime = videoEl.currentTime;
	}

	function seekBy(delta: number) {
		if (!videoEl) return;
		seekTo(videoEl.currentTime + delta);
		seekFeedback = { delta, id: Date.now() };
		clearTimeout(feedbackTimer ?? undefined);
		feedbackTimer = setTimeout(() => (seekFeedback = null), 780);
		showControlsTemporarily();
	}

	/*
	 * A single click is the play/pause gesture; the timer lets a double click
	 * on either half seek without also toggling playback.
	 */
	function handleSurfaceClick(event: MouseEvent) {
		if ((event.target as HTMLElement).closest('.player-hud')) return;
		if (clickTimer) return;
		clickTimer = setTimeout(() => {
			clickTimer = null;
			togglePlay();
		}, 220);
	}

	function handleVideoDoubleClick(event: MouseEvent) {
		if ((event.target as HTMLElement).closest('.player-hud')) return;
		if (clickTimer) {
			clearTimeout(clickTimer);
			clickTimer = null;
		}
		const rect = containerEl.getBoundingClientRect();
		const isLeftSide = event.clientX - rect.left < rect.width / 2;
		seekBy(isLeftSide ? -10 : 10);
	}

	function toggleMute() {
		if (videoEl) videoEl.muted = !videoEl.muted;
	}

	function handleVolumeChange() {
		if (!videoEl) return;
		volume = videoEl.volume;
		muted = videoEl.muted;
		try {
			localStorage.setItem('neotv:player:volume', String(volume));
		} catch {
			/* storage can be unavailable in private windows */
		}
	}

	function setVolume(value: number) {
		if (!videoEl) return;
		const next = Math.max(0, Math.min(1, value));
		videoEl.volume = next;
		videoEl.muted = next === 0;
	}

	async function toggleFullscreen() {
		if (!containerEl) return;
		try {
			if (document.fullscreenElement) {
				await document.exitFullscreen();
			} else {
				await containerEl.requestFullscreen();
			}
		} catch (e) {
			console.error('[Player] Fullscreen failed:', e);
		}
	}

	function syncFullscreen() {
		fullscreen = document.fullscreenElement === containerEl;
	}

	function isTypingTarget(target: EventTarget | null): boolean {
		const el = target as HTMLElement | null;
		if (!el || typeof el.closest !== 'function') return false;
		return !!el.closest(
			'input, textarea, select, button, a, [contenteditable="true"], dialog, [role="menu"]'
		);
	}

	function handleKeydown(e: KeyboardEvent) {
		if (showPopup || isTypingTarget(e.target)) return;

		switch (e.key) {
			case ' ':
			case 'k':
				e.preventDefault();
				togglePlay();
				break;
			case 'm':
				e.preventDefault();
				toggleMute();
				break;
			case 'f':
				e.preventDefault();
				void toggleFullscreen();
				break;
			case 'j':
				e.preventDefault();
				seekBy(-10);
				break;
			case 'l':
				e.preventDefault();
				seekBy(10);
				break;
			case 'ArrowLeft':
				e.preventDefault();
				seekBy(e.shiftKey ? -30 : -5);
				break;
			case 'ArrowRight':
				e.preventDefault();
				seekBy(e.shiftKey ? 30 : 5);
				break;
			case 'ArrowUp':
				e.preventDefault();
				if (videoEl) setVolume(videoEl.volume + 0.1);
				break;
			case 'ArrowDown':
				e.preventDefault();
				if (videoEl) setVolume(videoEl.volume - 0.1);
				break;
			default:
				return;
		}
		showControlsTemporarily();
	}

	function setPlaybackRate(rate: number) {
		localPlaybackRate = rate;
		if (videoEl) {
			videoEl.playbackRate = rate;
		}
		onPlaybackRateChange?.(rate);
	}

	function handleEpisodeSelect(episode: Episode, index: number) {
		showPopup = false;
		onEpisodeChange?.(episode, index);
	}

	let mediaErrorRecoveryCount = 0;
	const MAX_MEDIA_ERROR_RECOVERIES = 3;
	let networkErrorRetryCount = 0;
	const MAX_NETWORK_ERROR_RETRIES = 2;

	async function updateCacheStats() {
		try {
			if (!isTauri()) return;
			const [count, bytes] = await invoke<[number, number]>('preloader_stats');
			cacheStats = { count, bytes };
		} catch (e) {
			console.error('[Debug] Failed to get cache stats:', e);
		}
	}

	async function setWorkerCount(count: number) {
		try {
			if (!isTauri()) return;
			await invoke('preloader_set_workers', { count });
			workerCount = count;
			console.log(`[Debug] Worker count set to ${count}`);
		} catch (e) {
			console.error('[Debug] Failed to set worker count:', e);
		}
	}

	async function stopPreloader() {
		try {
			if (!isTauri()) return;
			await invoke('preloader_stop');
			cacheStats = null;
			console.log('[Debug] Preloader stopped');
		} catch (e) {
			console.error('[Debug] Failed to stop preloader:', e);
		}
	}

	function createRustLoaderClass(instanceId: number) {
		return class RustLoader implements Loader<LoaderContext> {
			context: LoaderContext | null = null;
			stats: LoaderStats = {
				aborted: false,
				loaded: 0,
				retry: 0,
				total: 0,
				chunkCount: 0,
				bwEstimate: 0,
				loading: { start: 0, end: 0, first: 0 },
				parsing: { start: 0, end: 0 },
				buffering: { start: 0, end: 0, first: 0 }
			};
			private abortController: AbortController | null = null;
			private loaderInstanceId: number;

			constructor(config: HlsConfig) {
				// hls.js passes its configuration; the Rust loader uses its own timeouts
				void config;
				this.loaderInstanceId = instanceId;
			}

			destroy(): void {
				this.abortController?.abort();
				this.context = null;
			}

			abort(): void {
				this.abortController?.abort();
				this.stats.aborted = true;
			}

			load(
				context: LoaderContext,
				config: LoaderConfiguration,
				callbacks: LoaderCallbacks<LoaderContext>
			): void {
				void config;

				if (this.loaderInstanceId !== currentInstanceId) {
					console.log(
						'[RustLoader] Discarding stale request, instanceId:',
						this.loaderInstanceId,
						'current:',
						currentInstanceId
					);
					return;
				}
				this.context = context;
				this.stats.loading.start = performance.now();
				this.stats.aborted = false;
				this.abortController = new AbortController();

				const type = context.type;
				const url = context.url;
				const playlistTypes: string[] = [
					'manifest',
					'level',
					'audioTrack',
					'subtitle',
					'subtitleTrack'
				];

				if (playlistTypes.includes(type)) {
					console.log('[RustLoader] Fetching m3u8:', url);
					if (!isTauri()) {
						callbacks.onError({ code: 500, text: 'Not in Tauri' }, context, null, this.stats);
						return;
					}

					invoke<string>('fetch_hls_m3u8', {
						url,
						adFiltering: settingsStore.adFilteringEnabled
					})
						.then((content) => {
							if (this.loaderInstanceId !== currentInstanceId) {
								console.log('[RustLoader] Discarding stale m3u8 response');
								return;
							}
							this.stats.loading.end = performance.now();
							this.stats.loaded = content.length;
							this.stats.total = content.length;
							callbacks.onSuccess({ code: 200, data: content, url }, this.stats, context, null);
						})
						.catch((e) => {
							if (this.loaderInstanceId !== currentInstanceId) return;
							callbacks.onError({ code: 500, text: String(e) }, context, null, this.stats);
						});
				} else {
					console.log('[RustLoader] Fetching segment:', url);
					if (!isTauri()) {
						callbacks.onError({ code: 500, text: 'Not in Tauri' }, context, null, this.stats);
						return;
					}
					invoke<number[]>('fetch_hls_segment', { url })
						.then((data) => {
							if (this.loaderInstanceId !== currentInstanceId) {
								console.log('[RustLoader] Discarding stale segment response');
								return;
							}
							const buffer = new Uint8Array(data).buffer;
							this.stats.loading.end = performance.now();
							this.stats.loaded = data.length;
							this.stats.total = data.length;
							callbacks.onSuccess({ code: 200, data: buffer, url }, this.stats, context, null);
						})
						.catch((e) => {
							if (this.loaderInstanceId !== currentInstanceId) {
								return;
							}
							callbacks.onError({ code: 500, text: String(e) }, context, null, this.stats);
						});
				}
			}
		};
	}

	async function initHls() {
		console.log('[HLS] initHls called:', { type, src });
		mediaErrorRecoveryCount = 0;
		networkErrorRetryCount = 0;

		if (type !== 'hls') {
			console.log('[HLS] type is not hls, skipping');
			return;
		}

		if (!src) {
			console.log('[HLS] src is empty, skipping');
			return;
		}

		const { default: Hls, Events, ErrorTypes, ErrorDetails } = await import('hls.js');

		if (Hls.isSupported()) {
			console.log('[HLS] Hls.isSupported() = true, creating custom loader');

			currentInstanceId = nextInstanceId++;
			hls = new Hls({
				enableWorker: true,
				lowLatencyMode: false,
				debug: false,
				preferManagedMediaSource: false,
				enableSoftwareAES: true,
				stretchShortVideoTrack: true,
				defaultAudioCodec: 'mp4a.40.2',
				loader: isTauri() ? createRustLoaderClass(currentInstanceId) : undefined,
				autoStartLoad: true,
				startLevel: -1,
				maxBufferLength: 300,
				maxMaxBufferLength: 600,
				maxBufferSize: 2 * 1000 * 1000 * 1000,
				maxBufferHole: 2.0,
				backBufferLength: 120
			});

			hls.on(Events.ERROR, (_: unknown, data: ErrorData) => {
				console.error('[HLS] Error:', data);
				if (data.fatal && hls) {
					switch (data.type) {
						case ErrorTypes.NETWORK_ERROR:
							console.error('[HLS] Network error');
							networkErrorRetryCount++;
							if (networkErrorRetryCount <= MAX_NETWORK_ERROR_RETRIES) {
								console.warn(
									`[HLS] Network error, retry attempt ${networkErrorRetryCount}/${MAX_NETWORK_ERROR_RETRIES}`
								);
								hls.startLoad();
								return;
							}
							hls.destroy();
							hls = null;
							error = '网络连接失败，请检查网络';
							return;
						case ErrorTypes.MEDIA_ERROR:
							if (data.details === ErrorDetails.BUFFER_ADD_CODEC_ERROR) {
								mediaErrorRecoveryCount++;
								if (mediaErrorRecoveryCount <= MAX_MEDIA_ERROR_RECOVERIES) {
									console.warn(
										`[HLS] Codec error, recovery attempt ${mediaErrorRecoveryCount}/${MAX_MEDIA_ERROR_RECOVERIES}`
									);
									hls.recoverMediaError();
								} else {
									console.error('[HLS] Codec error recovery exhausted');
									hls.destroy();
									hls = null;
									error = '视频解码失败，暂不支持该格式';
								}
								return;
							}
							if (data.details === ErrorDetails.MANIFEST_INCOMPATIBLE_CODECS_ERROR) {
								mediaErrorRecoveryCount++;
								if (mediaErrorRecoveryCount <= MAX_MEDIA_ERROR_RECOVERIES) {
									console.warn(
										`[HLS] Manifest incompatibility, recovery attempt ${mediaErrorRecoveryCount}/${MAX_MEDIA_ERROR_RECOVERIES}`
									);
									hls.recoverMediaError();
								} else {
									console.error('[HLS] Manifest incompatibility recovery exhausted');
									hls.destroy();
									hls = null;
									error = '视频编码不兼容，请尝试其他片源';
								}
								return;
							}
							if (data.details === ErrorDetails.BUFFER_APPEND_ERROR) {
								mediaErrorRecoveryCount++;
								console.warn(
									`[HLS] Buffer append error, count ${mediaErrorRecoveryCount}/${MAX_MEDIA_ERROR_RECOVERIES}`
								);
								if (mediaErrorRecoveryCount > MAX_MEDIA_ERROR_RECOVERIES) {
									console.error('[HLS] Buffer append error recovery exhausted');
									hls.destroy();
									hls = null;
									error = '视频缓冲失败，请尝试其他片源';
								} else {
									hls.recoverMediaError();
								}
								return;
							}
							hls.recoverMediaError();
							mediaErrorRecoveryCount = 0;
							return;
						default:
							error = '视频播放失败';
							break;
					}
					onError?.('HLS load error: ' + data.type);
				}
			});

			console.log('[HLS] Loading source via Rust loader:', src);
			hls.loadSource(src);
			hls.attachMedia(videoEl);
			hls.on(Events.MANIFEST_PARSED, () => {
				console.log('[HLS] MANIFEST_PARSED event fired');
				loading = false;
				if (autoplay) {
					videoEl.play().catch(() => {});
				}
				onReady?.();
			});
		} else {
			console.error('[HLS] Hls.isSupported() = false, cannot play HLS');
			error = '当前浏览器不支持 HLS 播放';
		}
	}

	onMount(() => {
		console.log('[HLS] onMount called:', { type, src, hasVideoEl: !!videoEl });

		/* Restore the last volume before the first frame, so it does not jump. */
		try {
			const stored = parseFloat(localStorage.getItem('neotv:player:volume') ?? '');
			if (Number.isFinite(stored) && videoEl) {
				videoEl.volume = Math.max(0, Math.min(1, stored));
				volume = videoEl.volume;
			}
		} catch {
			/* storage can be unavailable in private windows */
		}

		document.addEventListener('fullscreenchange', syncFullscreen);

		if (!isTauri()) return;
		invoke('preloader_set_max_cache_size', {
			bytes: settingsStore.preloaderCacheSizeMB * 1024 * 1024
		});
		invoke('preloader_set_workers', { count: settingsStore.preloaderWorkerCount });

		if (type === 'native' && src) {
			console.log('[HLS] Using native player');
			loading = false;
			if (autoplay) {
				videoEl.play().catch(() => {});
			}
			onReady?.();
		} else if (type === 'hls') {
			console.log('[HLS] Calling initHls...');
			initHls();
		} else {
			console.log('[HLS] onMount: no conditions matched, type:', type, 'src:', src);
		}
	});

	onDestroy(async () => {
		isUnmounting = true;
		clearTimeout(controlsTimeout);
		clearTimeout(clickTimer ?? undefined);
		clearTimeout(feedbackTimer ?? undefined);
		clearTimeout(waitingTimer ?? undefined);
		document.removeEventListener('fullscreenchange', syncFullscreen);
		if (hls) {
			hls.destroy();
		}
		if (!isTauri()) return;
		await invoke('preloader_stop');
	});

	function handleTimeUpdate() {
		if (videoEl) {
			currentTime = videoEl.currentTime;
			duration = videoEl.duration || 0;
			onTimeUpdate?.(currentTime, duration);
		}
	}

	function handleProgress() {
		if (!videoEl) return;
		const ranges = videoEl.buffered;
		if (ranges.length > 0) buffered = ranges.end(ranges.length - 1);
	}

	function handlePlay() {
		playing = true;
		waiting = false;
		showControlsTemporarily();
	}

	function handlePause() {
		playing = false;
		waiting = false;
		clearTimeout(controlsTimeout);
		showControls = true;
	}

	function handleWaiting() {
		clearTimeout(waitingTimer ?? undefined);
		waitingTimer = setTimeout(() => {
			if (videoEl && !videoEl.paused && videoEl.readyState < 3) waiting = true;
		}, 320);
	}

	function handlePlaying() {
		clearTimeout(waitingTimer ?? undefined);
		waiting = false;
		loading = false;
	}

	function handleEnded() {
		playing = false;
		showControls = true;
		onEnded?.();
	}

	function handleError() {
		if (isUnmounting) return;
		console.error('[HLS] handleError called, video error:', videoEl?.error);
		loading = false;
		error = '视频播放失败';
		onError?.('Video playback error');
	}

	function handleLoadedMetadata() {
		if (!videoEl) return;
		duration = videoEl.duration || 0;
		if (initialPosition > 0 && !positionRestored) {
			const limit = Number.isFinite(videoEl.duration) ? Math.max(0, videoEl.duration - 0.5) : null;
			videoEl.currentTime = limit === null ? initialPosition : Math.min(initialPosition, limit);
			positionRestored = true;
		}
	}

	function handleCanPlay() {
		loading = false;
		clearTimeout(waitingTimer ?? undefined);
		waiting = false;
	}

	async function retryPlayback() {
		error = null;
		loading = true;
		positionRestored = false;
		mediaErrorRecoveryCount = 0;
		networkErrorRetryCount = 0;
		if (hls) {
			hls.destroy();
			hls = null;
		}
		if (type === 'hls') {
			await initHls();
			return;
		}
		videoEl.load();
		loading = false;
		if (autoplay) void videoEl.play().catch(() => {});
		onReady?.();
	}

	function openPopup(section: 'top' | 'episodes') {
		popupSection = section;
		showPopup = true;
		showControls = true;
		clearTimeout(controlsTimeout);
	}

	function closePopup() {
		showPopup = false;
		scheduleControlsHide();
	}
</script>

<svelte:window onkeydown={handleKeydown} />

<PlayerSettingsPopup
	show={showPopup}
	section={popupSection}
	playbackRate={localPlaybackRate}
	{availableSources}
	{currentSourceIndex}
	{episodes}
	{currentEpisodeIndex}
	speedOptions={SPEED_OPTIONS}
	onClose={closePopup}
	onPlaybackRateChange={setPlaybackRate}
	{onSourceChange}
	onEpisodeSelect={handleEpisodeSelect}
/>

<div
	class="relative h-full w-full bg-black select-none"
	class:cursor-none={!showControls && playing}
	bind:this={containerEl}
	onmousemove={showControlsTemporarily}
	ondblclick={handleVideoDoubleClick}
	onclick={handleSurfaceClick}
	onkeydown={(event) => {
		if (event.target !== event.currentTarget) return;
		if (event.key === ' ' || event.key === 'Enter') {
			event.preventDefault();
			event.stopPropagation();
			togglePlay();
		}
	}}
	role="button"
	tabindex="0"
	aria-label={playing ? '暂停视频' : '播放视频'}
>
	{#if loading}
		<div class="absolute inset-0 z-10 flex items-center justify-center">
			<div
				class="grid size-12 place-items-center rounded-full border border-white/12 bg-white/8 text-white backdrop-blur-md"
				role="status"
				aria-label="正在载入视频"
			>
				<svg viewBox="0 0 24 24" fill="none" class="size-6 animate-spin" aria-hidden="true">
					<circle
						cx="12"
						cy="12"
						r="9"
						stroke="currentColor"
						stroke-opacity="0.25"
						stroke-width="2.5"
					/>
					<path
						d="M21 12a9 9 0 0 0-9-9"
						stroke="currentColor"
						stroke-width="2.5"
						stroke-linecap="round"
					/>
				</svg>
			</div>
		</div>
	{:else if waiting}
		<div
			class="pointer-events-none absolute inset-0 z-10 grid place-items-center"
			role="status"
			aria-label="正在缓冲"
		>
			<div
				class="grid size-11 place-items-center rounded-full border border-white/12 bg-[var(--player-chrome)] text-white backdrop-blur-md"
			>
				<svg viewBox="0 0 24 24" fill="none" class="size-5 animate-spin" aria-hidden="true">
					<circle
						cx="12"
						cy="12"
						r="9"
						stroke="currentColor"
						stroke-opacity="0.25"
						stroke-width="2.5"
					/>
					<path
						d="M21 12a9 9 0 0 0-9-9"
						stroke="currentColor"
						stroke-width="2.5"
						stroke-linecap="round"
					/>
				</svg>
			</div>
		</div>
	{/if}

	{#if error}
		<div
			class="absolute inset-0 z-20 flex flex-col items-center justify-center gap-2 bg-black/80 px-6 text-center text-white"
			role="alert"
		>
			<div class="mb-1 grid size-12 place-items-center rounded-full bg-white/10">
				<WarningCircle size={22} aria-hidden="true" />
			</div>
			<p class="text-[15px] font-semibold">{error}</p>
			<p class="text-[12.5px] text-white/60">可以重试，或返回上一页换一个片源</p>
			<div class="mt-3 flex items-center gap-2">
				<button
					type="button"
					class="press h-9 rounded-full bg-accent px-5 text-[13px] font-semibold text-accent-label hover:brightness-105"
					onclick={retryPlayback}
				>
					重试
				</button>
				<button
					type="button"
					class="press h-9 rounded-full border border-white/14 bg-white/10 px-5 text-[13px] font-medium text-white hover:bg-white/16"
					onclick={() => onReturn?.()}
				>
					返回
				</button>
			</div>
		</div>
	{/if}

	{#if seekFeedback}
		<div
			class="pointer-events-none absolute inset-0 z-40 grid place-items-center"
			aria-live="polite"
		>
			<div
				class="animate-rise flex items-center gap-1.5 rounded-full border border-white/12 bg-[var(--player-chrome)] px-4 py-2 text-[12.5px] font-semibold text-white shadow-float backdrop-blur-xl"
			>
				{#if seekFeedback.delta < 0}
					<ArrowCounterClockwise size={15} weight="bold" aria-hidden="true" />
				{:else}
					<ArrowClockwise size={15} weight="bold" aria-hidden="true" />
				{/if}
				{seekFeedback.delta < 0 ? '快退' : '快进'}
				{Math.abs(seekFeedback.delta)} 秒
			</div>
		</div>
	{/if}

	<video
		bind:this={videoEl}
		src={type === 'native' ? src : undefined}
		{poster}
		class="h-full w-full bg-black object-contain select-none"
		playsinline
		onplay={handlePlay}
		onpause={handlePause}
		ontimeupdate={handleTimeUpdate}
		onprogress={handleProgress}
		onloadedmetadata={handleLoadedMetadata}
		onwaiting={handleWaiting}
		onplaying={handlePlaying}
		onvolumechange={handleVolumeChange}
		onended={handleEnded}
		onerror={handleError}
		oncanplay={handleCanPlay}
	>
		<track kind="captions" src="data:text/vtt;charset=utf-8,WEBVTT%0A%0A" label="无字幕" />
	</video>

	<PlayerControls
		{currentTime}
		{duration}
		{buffered}
		{playing}
		{muted}
		{volume}
		{fullscreen}
		ready={!loading && !error}
		{showControls}
		{showFullscreenButton}
		showSettings={showPopup}
		{showDebug}
		{workerCount}
		{cacheStats}
		logs={debugLogs}
		{title}
		sourceName={availableSources[currentSourceIndex]?.source_name ?? ''}
		episodeLabel={episodes[currentEpisodeIndex]?.episode ?? ''}
		episodeCount={episodes.length}
		{onReturn}
		onTogglePlay={togglePlay}
		onSeek={seekTo}
		onSeekRelative={seekBy}
		onToggleMute={toggleMute}
		onVolumeChange={setVolume}
		onToggleFullscreen={toggleFullscreen}
		onOpenSettings={() => openPopup('top')}
		onOpenEpisodes={() => openPopup('episodes')}
		onToggleDebug={() => {
			showDebug = !showDebug;
			showControls = true;
			if (showDebug) clearTimeout(controlsTimeout);
			else scheduleControlsHide();
		}}
		onUpdateCacheStats={updateCacheStats}
		onSetWorkerCount={setWorkerCount}
		onStopPreloader={stopPreloader}
	/>
</div>
