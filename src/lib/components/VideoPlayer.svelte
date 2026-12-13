<script lang="ts">
	import { onMount, onDestroy, untrack } from 'svelte';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { CaretDoubleLeft, CaretDoubleRight, Check, WarningCircle } from 'phosphor-svelte';
	import { settingsStore, type FitMode } from '#lib/stores/settings.svelte';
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
	import Spinner from '#lib/ui/Spinner.svelte';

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
		onDownload?: () => void;
		downloadStarted?: boolean;
		/** Extra request headers for HLS playlist and segment fetches (a rule's UA/Referer). */
		requestHeaders?: Record<string, string>;
		/** True while the caller is still resolving a playable URL: the waiting stage. */
		resolving?: boolean;
		/** The waiting stage's one line; defaults to `正在查找播放地址…`. */
		resolvingHint?: string;
		/** In-place recovery: what failed and the line/episode pickers that fix it. */
		recovery?: {
			title: string;
			detail?: string;
			lines: { id: string; label: string; meta?: string; active: boolean }[];
			lineLabel?: string;
			episodes?: { id: string; label: string; active: boolean }[];
			onLine: (id: string) => void;
			onEpisode?: (id: string) => void;
			onRetry?: () => void;
			onLeave?: () => void;
			leaveLabel?: string;
		} | null;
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
		onSourceChange,
		onDownload,
		downloadStarted = false,
		requestHeaders = {},
		resolving = false,
		resolvingHint = '',
		recovery = null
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
	/*
	 * Double tap / double click on a half of the film seeks and answers on that
	 * half: a panel over the tapped side, a bubble with the icon and the seconds.
	 * Repeated taps on the same side add up (10 → 20 → 30) instead of restarting
	 * at 10, which is what the eye expects when it is tapping to catch up.
	 */
	const TAP_SEEK_STEP = 10;
	let tapSeek = $state<{ side: 'back' | 'forward'; seconds: number; id: number } | null>(null);
	let tapChain = { side: null as 'back' | 'forward' | null, seconds: 0, at: 0 };
	let tapSeekTimer: ReturnType<typeof setTimeout> | null = null;
	let positionRestored = false;
	let feedbackTimer: ReturnType<typeof setTimeout> | null = null;
	let waitingTimer: ReturnType<typeof setTimeout> | null = null;

	/* The waiting stage owns its clock: the caller only says "still resolving". */
	let resolvingStartedAt = 0;
	let resolvingWaited = $state(0);
	let resolvingTimer: ReturnType<typeof setInterval> | null = null;

	/* Which `type:src` is loaded, and the generation that owns it: the player
	   survives a resolve, a line switch and a failure, so the address arrives as
	   a prop change rather than at mount. The sentinel is a value no real key can
	   equal, so the first effect run always settles the stage, even with no src. */
	let loadedSourceKey = '\u0000';
	let sourceGeneration = 0;

	const SPEED_OPTIONS = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;

	/*
	 * How the picture fills the screen. The class list is written out in full
	 * because Tailwind scans the source, and the choice is read from the store
	 * so the film player and the episode player can never disagree.
	 */
	const FIT_CLASS: Record<FitMode, string> = {
		contain: 'object-contain',
		cover: 'object-cover',
		fill: 'object-fill'
	};
	const fitClass = $derived(FIT_CLASS[settingsStore.fit] ?? FIT_CLASS.contain);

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
		if (!resolving) return;
		/* Nothing is playable while a resolve is in flight: no audio under the
		   waiting stage. */
		videoEl?.pause();
		resolvingStartedAt = Date.now();
		resolvingWaited = 0;
		resolvingTimer = setInterval(() => {
			resolvingWaited = Math.floor((Date.now() - resolvingStartedAt) / 1000);
		}, 1000);
		return () => {
			if (resolvingTimer) clearInterval(resolvingTimer);
			resolvingTimer = null;
		};
	});

	/*
	 * The caller cleared its recovery panel: that is a retry. When the address is
	 * unchanged the source effect below has nothing to do, so the stage rebuilds
	 * the same pipeline here; a changed address is left to that effect.
	 */
	let hadRecovery = false;
	$effect(() => {
		if (recovery) {
			hadRecovery = true;
			return;
		}
		if (!hadRecovery) return;
		hadRecovery = false;
		const key = src ? `${type}:${src}` : '';
		if (key !== loadedSourceKey) return;
		untrack(() => loadSource(src, type));
	});

	/*
	 * One effect owns the source. Empty means "nothing resolved yet": the stage
	 * stays black under the waiting panel rather than counting as a failure. A
	 * new key tears down the old pipeline (hls included) and starts the next one.
	 */
	$effect(() => {
		const source = src;
		const kind = type;
		const key = source ? `${kind}:${source}` : '';
		if (key === loadedSourceKey) return;
		loadedSourceKey = key;
		untrack(() => loadSource(source, kind));
	});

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
		if (!videoEl || !src) return;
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

	/** Double-tap/double-click seek, with a burst on the half that was tapped. */
	function tapSeekBy(side: 'back' | 'forward') {
		if (!videoEl) return;
		const now = Date.now();
		const chained = tapChain.side === side && now - tapChain.at < 900;
		const seconds = chained ? tapChain.seconds + TAP_SEEK_STEP : TAP_SEEK_STEP;
		tapChain = { side, seconds, at: now };

		seekTo(videoEl.currentTime + (side === 'back' ? -seconds : seconds));
		seekFeedback = null;
		tapSeek = { side, seconds, id: now };
		clearTimeout(tapSeekTimer ?? undefined);
		tapSeekTimer = setTimeout(() => {
			tapSeek = null;
			tapChain = { side: null, seconds: 0, at: 0 };
		}, 800);
	}

	/*
	 * One tap on the film reveals or hides the chrome; it never starts or stops
	 * the picture — the transport owns that, and space does it from the keyboard.
	 * A second tap inside the double-tap window on the same half is a seek, and
	 * it puts the chrome back the way the first tap found it, so a seek leaves no
	 * trace on screen.
	 *
	 * Hiding answers at once, but revealing waits out the double-tap window first:
	 * a seek that starts right after a tap must not flash the whole HUD on its way
	 * in. That delay is the only thing standing between "seek" and "seek + a
	 * chrome burst nobody asked for".
	 */
	const DOUBLE_TAP_MS = 280;
	let lastTap = { at: 0, x: 0, y: 0, chromeBefore: true };
	let revealTimer: ReturnType<typeof setTimeout> | null = null;

	function handleSurfaceClick(event: MouseEvent) {
		if ((event.target as HTMLElement).closest('.player-hud')) return;
		const now = performance.now();
		const doubled =
			now - lastTap.at < DOUBLE_TAP_MS &&
			Math.hypot(event.clientX - lastTap.x, event.clientY - lastTap.y) < 90;

		if (doubled) {
			/* The seek is the answer: drop the reveal the first tap queued, put the
			   chrome back the way it was found, and let the burst speak alone. */
			clearTimeout(revealTimer ?? undefined);
			revealTimer = null;
			showControls = lastTap.chromeBefore;
			lastTap = { ...lastTap, at: 0 };
			pointerMoveAllowedAt = now + 400;
			const rect = containerEl.getBoundingClientRect();
			tapSeekBy(event.clientX - rect.left < rect.width / 2 ? 'back' : 'forward');
			return;
		}

		lastTap = {
			at: now,
			x: event.clientX,
			y: event.clientY,
			chromeBefore: showControls
		};

		if (showControls) {
			toggleChrome();
			return;
		}

		clearTimeout(revealTimer ?? undefined);
		revealTimer = setTimeout(() => {
			revealTimer = null;
			if (!showControls) toggleChrome();
		}, DOUBLE_TAP_MS);
	}

	/*
	 * A pointer that only jitters while it clicks must not wake the chrome: a
	 * double click moves the mouse a pixel or two, and it used to be enough for
	 * `mousemove` to bring the whole HUD back over the seek it had just answered.
	 * Real movement still reveals it; a touch drag belongs to the film.
	 */
	const POINTER_DRIFT_PX = 6;
	let lastPointer = { x: Number.NaN, y: Number.NaN };
	let pointerMoveAllowedAt = 0;

	function handleSurfacePointerMove(event: PointerEvent) {
		if (event.pointerType === 'touch') return;
		const drift = Math.hypot(event.clientX - lastPointer.x, event.clientY - lastPointer.y);
		lastPointer = { x: event.clientX, y: event.clientY };
		if (Number.isFinite(drift) && drift < POINTER_DRIFT_PX) return;
		if (performance.now() < pointerMoveAllowedAt) return;
		showControlsTemporarily();
	}

	/* Reveal or hide the chrome, and keep the keyboard on the film. */
	function toggleChrome() {
		showControls = !showControls;
		clearTimeout(controlsTimeout);
		if (showControls) scheduleControlsHide();
		containerEl?.focus({ preventScroll: true });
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

	/*
	 * Only text entry and open popovers keep the transport keys for themselves.
	 * A focused chip is not a reason for space to stop working: Enter still
	 * presses whatever control has focus, space always drives the film.
	 */
	function isTypingTarget(target: EventTarget | null): boolean {
		const el = target as HTMLElement | null;
		if (!el || typeof el.closest !== 'function') return false;
		return !!el.closest('input, textarea, select, [contenteditable="true"], dialog, [role="menu"]');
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
						adFiltering: settingsStore.adFilteringEnabled,
						headers: requestHeaders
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
					invoke<number[]>('fetch_hls_segment', { url, headers: requestHeaders })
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

	/** One failure path: the stage's card and the caller's recovery see the same thing. */
	function fail(message: string) {
		error = message;
		onError?.(message);
	}

	/** Swap the pipeline for a source (or for none) without remounting the stage. */
	function loadSource(source: string, kind: 'native' | 'hls') {
		const generation = ++sourceGeneration;
		error = null;
		waiting = false;
		loading = Boolean(source);
		positionRestored = false;
		mediaErrorRecoveryCount = 0;
		networkErrorRetryCount = 0;
		clearTimeout(waitingTimer ?? undefined);
		if (hls) {
			hls.destroy();
			hls = null;
		}
		if (!source) {
			videoEl?.pause();
			loading = false;
			return;
		}
		if (kind === 'native') {
			loading = false;
			/* `load()` also revives a media element that failed on this same URL. */
			videoEl?.load();
			if (autoplay) void videoEl?.play().catch(() => {});
			onReady?.();
			return;
		}
		void initHls(generation, source, kind);
	}

	async function initHls(generation: number, source: string, kind: 'native' | 'hls') {
		console.log('[HLS] initHls called:', { type: kind, src: source });
		mediaErrorRecoveryCount = 0;
		networkErrorRetryCount = 0;

		if (kind !== 'hls') {
			console.log('[HLS] type is not hls, skipping');
			return;
		}

		if (!source) {
			console.log('[HLS] src is empty, skipping');
			return;
		}

		const { default: Hls, Events, ErrorTypes, ErrorDetails } = await import('hls.js');
		if (generation !== sourceGeneration) return;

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
							fail('网络连接失败，请检查网络');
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
									fail('视频解码失败，暂不支持该格式');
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
									fail('视频编码不兼容，请尝试其他片源');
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
									fail('视频缓冲失败，请尝试其他片源');
								} else {
									hls.recoverMediaError();
								}
								return;
							}
							hls.recoverMediaError();
							mediaErrorRecoveryCount = 0;
							return;
						default:
							fail('视频播放失败');
							return;
					}
				}
			});

			console.log('[HLS] Loading source via Rust loader:', source);
			hls.loadSource(source);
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
			fail('当前浏览器不支持 HLS 播放');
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

		/* The preloader lives in the host; the browser preview plays without it. */
		if (isTauri()) {
			void invoke('preloader_set_max_cache_size', {
				bytes: settingsStore.preloaderCacheSizeMB * 1024 * 1024
			});
			void invoke('preloader_set_workers', { count: settingsStore.preloaderWorkerCount });
		}
	});

	onDestroy(async () => {
		isUnmounting = true;
		clearTimeout(controlsTimeout);
		clearTimeout(feedbackTimer ?? undefined);
		clearTimeout(tapSeekTimer ?? undefined);
		clearTimeout(waitingTimer ?? undefined);
		clearTimeout(revealTimer ?? undefined);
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
		fail('视频播放失败');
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
			await initHls(++sourceGeneration, src, type);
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

<!-- One seek glyph for every path: double tap, arrow keys, the 10-second chips.
     Direction is the icon, distance is the number; no sentence. -->
{#snippet seekBubble(side: 'back' | 'forward', seconds: number, animated: boolean)}
	<div
		class="seek-bubble player-chrome bg-black/50"
		data-animate={animated}
		role="img"
		aria-label="{side === 'back' ? '快退' : '快进'} {seconds} 秒"
	>
		{#if side === 'back'}
			<CaretDoubleLeft size={26} weight="bold" aria-hidden="true" />
		{:else}
			<CaretDoubleRight size={26} weight="bold" aria-hidden="true" />
		{/if}
		<span class="tnum text-[19px] leading-none font-semibold text-white">
			{seconds}<span class="ml-px text-[10px] font-medium text-white/55">秒</span>
		</span>
	</div>
{/snippet}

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
	{onDownload}
	{downloadStarted}
/>

<div
	class="relative h-full w-full bg-black select-none"
	class:cursor-none={!showControls && playing}
	bind:this={containerEl}
	onpointermove={handleSurfacePointerMove}
	onclick={handleSurfaceClick}
	onkeydown={(event) => {
		/* Enter mirrors the tap; space belongs to the transport (window handler). */
		if (event.target !== event.currentTarget || event.key !== 'Enter') return;
		event.preventDefault();
		toggleChrome();
	}}
	role="button"
	tabindex="0"
	aria-label={showControls ? '隐藏播放控件' : '显示播放控件'}
>
	{#if (loading || waiting) && !resolving && !recovery}
		<div class="pointer-events-none absolute inset-0 z-10 grid place-items-center">
			<div
				class="player-chrome grid size-11 place-items-center rounded-full bg-[var(--player-chrome)] text-white"
			>
				<Spinner class="size-5" label={loading ? '正在载入视频' : '正在缓冲'} />
			</div>
		</div>
	{/if}

	{#if error && !recovery}
		<div
			class="absolute inset-0 z-20 flex flex-col items-center justify-center gap-2 bg-black/75 px-6 text-center text-white"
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
					class="press h-9 rounded-full bg-accent px-5 text-[13px] font-semibold text-accent-label shadow-float hover:brightness-105"
					onclick={retryPlayback}
				>
					重试
				</button>
				<button
					type="button"
					class="player-chrome press h-9 rounded-full bg-[var(--player-chrome)] px-5 text-[13px] font-medium text-white/85 hover:bg-white/14 hover:text-white"
					onclick={() => onReturn?.()}
				>
					返回
				</button>
			</div>
		</div>
	{/if}

	{#if recovery}
		<div
			class="player-hud absolute inset-0 z-[80] overflow-y-auto overscroll-contain bg-black text-white"
		>
			<div class="flex min-h-full items-center justify-center px-6 py-8">
				<div class="w-full max-w-[28rem] text-center">
					<div class="mx-auto grid size-11 place-items-center rounded-full bg-white/10">
						<WarningCircle size={20} aria-hidden="true" />
					</div>
					<p class="mt-3 text-[15px] font-semibold">{recovery.title}</p>
					{#if recovery.detail}
						<p class="mx-auto mt-1 max-w-[23rem] text-[12.5px] leading-relaxed text-white/60">
							{recovery.detail}
						</p>
					{/if}

					{#if recovery.lines.length > 0}
						<section class="mt-5 text-left" aria-labelledby="player-recovery-lines">
							<h3 id="player-recovery-lines" class="mb-1.5 text-[11px] font-semibold text-white/55">
								{recovery.lineLabel ?? '线路'}
							</h3>
							<ul class="flex flex-col gap-1.5">
								{#each recovery.lines as line (line.id)}
									<li>
										<button
											type="button"
											onclick={() => recovery?.onLine(line.id)}
											aria-current={line.active ? 'true' : undefined}
											class="press flex min-h-9 w-full items-center gap-2 rounded-[10px] border px-3 text-left transition-colors pointer-coarse:min-h-11 {line.active
												? 'border-accent/40 bg-accent/15 text-white'
												: 'border-white/10 bg-white/5 text-white/70 hover:border-white/20 hover:bg-white/10 hover:text-white'}"
										>
											<span class="min-w-0 flex-1 truncate text-[12.5px] font-medium">
												{line.label}
											</span>
											{#if line.active}
												<Check
													size={12}
													weight="bold"
													class="shrink-0 text-accent"
													aria-hidden="true"
												/>
											{:else if line.meta}
												<span class="tnum shrink-0 text-[10.5px] text-white/45">{line.meta}</span>
											{/if}
										</button>
									</li>
								{/each}
							</ul>
						</section>
					{/if}

					{#if recovery.episodes && recovery.episodes.length > 0}
						<section class="mt-4 text-left" aria-labelledby="player-recovery-episodes">
							<h3
								id="player-recovery-episodes"
								class="mb-1.5 text-[11px] font-semibold text-white/55"
							>
								选集
							</h3>
							<div class="grid grid-cols-4 gap-1.5 sm:grid-cols-6">
								{#each recovery.episodes as episode (episode.id)}
									<button
										type="button"
										onclick={() => recovery?.onEpisode?.(episode.id)}
										aria-current={episode.active ? 'true' : undefined}
										class="press flex h-9 min-w-0 items-center justify-center rounded-[10px] border px-1.5 text-[11.5px] font-medium transition-colors pointer-coarse:h-11 {episode.active
											? 'border-accent/40 bg-accent/15 text-accent'
											: 'border-white/10 bg-white/5 text-white/70 hover:border-white/20 hover:bg-white/10 hover:text-white'}"
									>
										<span class="truncate">{episode.label}</span>
									</button>
								{/each}
							</div>
						</section>
					{/if}

					<div class="mt-5 flex flex-wrap items-center justify-center gap-2">
						{#if recovery.onRetry}
							<button
								type="button"
								onclick={() => recovery?.onRetry?.()}
								class="press h-9 rounded-full bg-accent px-5 text-[13px] font-semibold text-accent-label shadow-float hover:brightness-105 pointer-coarse:h-11"
							>
								重试
							</button>
						{/if}
						{#if recovery.onLeave}
							<button
								type="button"
								onclick={() => recovery?.onLeave?.()}
								class="press h-9 rounded-full border border-white/15 px-5 text-[13px] font-medium text-white/70 hover:border-white/25 hover:text-white pointer-coarse:h-11"
							>
								{recovery.leaveLabel ?? '返回'}
							</button>
						{/if}
					</div>
				</div>
			</div>
		</div>
	{/if}

	{#if resolving}
		<div
			class="player-hud absolute inset-0 z-[80] flex flex-col items-center justify-center gap-3 bg-black px-6 text-center text-white"
			role="status"
			aria-live="polite"
		>
			<div
				class="player-chrome grid size-12 place-items-center rounded-full bg-[var(--player-chrome)]"
			>
				<Spinner class="size-5" label="正在查找播放地址" />
			</div>
			<p class="text-[15px] font-semibold">{resolvingHint || '正在查找播放地址…'}</p>
			<p class="tnum text-[12px] leading-relaxed text-white/60">已等待 {resolvingWaited} 秒</p>
		</div>
	{/if}

	{#if seekFeedback}
		<!-- Above the chrome: a key press answers over the film, not under the HUD. -->
		<div class="pointer-events-none absolute inset-0 z-60 grid place-items-center">
			{@render seekBubble(
				seekFeedback.delta < 0 ? 'back' : 'forward',
				Math.abs(seekFeedback.delta),
				false
			)}
		</div>
	{/if}

	<video
		bind:this={videoEl}
		src={type === 'native' && src ? src : undefined}
		{poster}
		class="h-full w-full bg-black {fitClass} select-none"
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

	{#if tapSeek}
		<!--
			Side burst: the tapped half darkens under a soft veil and one glyph unit
			answers on that side — direction, then how far the chain has run. Keyed so
			a second tap restarts on the new total instead of swapping mid-flight.
		-->
		{#key tapSeek.id}
			<div
				class="seek-burst pointer-events-none absolute inset-0 z-30"
				data-side={tapSeek.side}
				aria-live="polite"
			>
				<div class="seek-burst-panel"></div>
				<div class="seek-burst-body" data-side={tapSeek.side}>
					{@render seekBubble(tapSeek.side, tapSeek.seconds, true)}
				</div>
			</div>
		{/key}
	{/if}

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
		{onDownload}
		{downloadStarted}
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

<style>
	/*
	 * Double-tap seek feedback. The tapped half darkens under a soft elliptical
	 * veil and a bubble answers on that side; the whole burst lives ~800ms and
	 * folds away on its own, so it never competes with the chrome.
	 */
	.seek-burst {
		animation: seek-burst 860ms var(--ease-out) both;
	}

	.seek-burst-panel {
		position: absolute;
		top: 0;
		bottom: 0;
		width: 62%;
	}

	.seek-burst[data-side='back'] .seek-burst-panel {
		left: 0;
		background: radial-gradient(
			120% 100% at 0% 50%,
			rgba(0, 0, 0, 0.62),
			rgba(0, 0, 0, 0.22) 55%,
			transparent 100%
		);
	}

	.seek-burst[data-side='forward'] .seek-burst-panel {
		right: 0;
		background: radial-gradient(
			120% 100% at 100% 50%,
			rgba(0, 0, 0, 0.62),
			rgba(0, 0, 0, 0.22) 55%,
			transparent 100%
		);
	}

	.seek-burst-body {
		position: absolute;
		top: 0;
		bottom: 0;
		display: grid;
		width: 50%;
		place-items: center;
		color: #fff;
	}

	/* Clear of the cutout when the burst lands on the side it lives on. */
	.seek-burst-body[data-side='back'] {
		left: 0;
		padding-left: max(0.5rem, var(--safe-left));
	}

	.seek-burst-body[data-side='forward'] {
		right: 0;
		padding-right: max(0.5rem, var(--safe-right));
	}

	/* A circle, not a pill: the glyph unit reads as one mark on the film. */
	.seek-bubble {
		display: grid;
		width: 4.75rem;
		height: 4.75rem;
		place-content: center;
		place-items: center;
		gap: 3px;
		border-radius: 999px;
		color: #fff;
	}

	.seek-bubble[data-animate='true'] {
		animation: seek-bubble 460ms var(--ease-spring) both;
	}

	@keyframes seek-burst {
		0% {
			opacity: 0;
		}
		14% {
			opacity: 1;
		}
		72% {
			opacity: 1;
		}
		100% {
			opacity: 0;
		}
	}

	@keyframes seek-bubble {
		from {
			opacity: 0;
			transform: scale(0.86);
		}
		60% {
			opacity: 1;
			transform: scale(1.05);
		}
		to {
			opacity: 1;
			transform: scale(1);
		}
	}
</style>
