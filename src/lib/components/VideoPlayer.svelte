<script lang="ts">
	import { onMount, onDestroy, untrack } from 'svelte';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { CaretDoubleLeft, CaretDoubleRight, WarningCircle } from 'phosphor-svelte';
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
	import { MORPH, morph } from '#lib/utils/morph';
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
		onNextSource?: () => void;
		onDownload?: () => void;
		downloadStarted?: boolean;
		/** Extra request headers for HLS playlist and segment fetches (a rule's UA/Referer). */
		requestHeaders?: Record<string, string>;
		/** True while the caller is still resolving a playable URL: the surface
		 *  shows its usual spinner over the film area and nothing else. */
		resolving?: boolean;
		/** A failure that happened before the surface had anything to play (a
		 *  resolve that never produced a playlist). It answers in the same chip as
		 *  a playback failure, so the viewer sees one kind of "this line is dead". */
		failureMessage?: string | null;
		/** Retry callback for {@link failureMessage}; playback failures keep the
		 *  player's own retry when the caller does not supply one. */
		onRetry?: () => void;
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
		onNextSource,
		onDownload,
		downloadStarted = false,
		requestHeaders = {},
		resolving = false,
		failureMessage = null,
		onRetry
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

	/* A resolve in flight has nothing to play: keep the surface quiet. */
	$effect(() => {
		if (!resolving) return;
		videoEl?.pause();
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

		const originals = {
			log: console.log,
			warn: console.warn,
			error: console.error
		};
		const wrap =
			(type: 'log' | 'warn' | 'error') =>
			(message: unknown, ...args: unknown[]) => {
				const msg = typeof message === 'string' ? message : String(message);
				originals[type](message, ...args);
				debugLogs = [
					...debugLogs,
					{
						timestamp: Date.now(),
						message: args.length > 0 ? `${msg} ${args.map((a) => String(a)).join(' ')}` : msg,
						type
					}
				].slice(-100);
			};

		console.log = wrap('log');
		console.warn = wrap('warn');
		console.error = wrap('error');

		return () => {
			console.log = originals.log;
			console.warn = originals.warn;
			console.error = originals.error;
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

	/*
	 * Pause and resume are one control set in two places: the transport morphs
	 * between the compact bar and the curtain instead of one disappearing while
	 * the other fades in, so the buttons never leave the screen.
	 */
	function togglePlay() {
		if (!videoEl || !src) return;
		if (videoEl.paused) {
			void morph(() => {
				playing = true;
				void videoEl.play().catch(() => {});
			});
		} else {
			void morph(() => {
				playing = false;
				videoEl.pause();
			});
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

	/** One failure path: the surface says it, and the caller hears it too. */
	function fail(message: string) {
		error = message;
		loading = false;
		waiting = false;
		clearTimeout(waitingTimer ?? undefined);
		/* A dead line never keeps the chrome away: the transport is where 线路,
		   选集 and 返回 live, and the failure is only a chip on the film. */
		showControls = true;
		clearTimeout(controlsTimeout);
		onError?.(message);
	}

	/** The one thing on screen when the picture is not: spinner, or a dead line. */
	const failure = $derived(error ?? failureMessage ?? null);

	function retryFailure() {
		if (onRetry) onRetry();
		else void retryPlayback();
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

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
	class="relative h-full w-full bg-black select-none"
	style:view-transition-name={MORPH.surface}
	class:cursor-none={!showControls && playing}
	bind:this={containerEl}
	onpointermove={handleSurfacePointerMove}
	onclick={handleSurfaceClick}
>
	{#if failure}
		<div class="pointer-events-none absolute inset-0 z-20 grid place-items-center px-6">
			<div
				class="player-chrome pointer-events-auto flex max-w-[min(28rem,100%)] items-center gap-2 rounded-full bg-[var(--player-chrome)] py-1.5 pr-1.5 pl-2 text-white shadow-float"
				role="alert"
			>
				<span class="grid size-8 shrink-0 place-items-center rounded-full bg-white/10">
					<WarningCircle size={18} aria-hidden="true" />
				</span>
				<p class="min-w-0 flex-1 text-subhead leading-snug text-white/85">{failure}</p>
				{#if onNextSource}
					<button
						type="button"
						class="press shrink-0 rounded-full bg-accent px-3 py-1.5 text-footnote font-semibold text-accent-label hover:brightness-105 pointer-coarse:min-h-10"
						onclick={onNextSource}
					>
						换一条线路
					</button>
				{/if}
				<button
					type="button"
					class="press shrink-0 rounded-full bg-white/14 px-3 py-1.5 text-footnote font-semibold text-white hover:bg-white/20 pointer-coarse:min-h-10"
					onclick={retryFailure}
				>
					重试
				</button>
			</div>
		</div>
	{:else if loading || waiting || resolving}
		<div class="pointer-events-none absolute inset-0 z-10 grid place-items-center">
			<div
				class="player-chrome grid size-11 place-items-center rounded-full bg-[var(--player-chrome)] text-white"
			>
				<Spinner class="size-5" label={loading ? '正在载入视频' : '正在缓冲'} />
			</div>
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
		style:view-transition-name={poster ? MORPH.poster : ''}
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
		ready={!loading}
		errored={Boolean(failure)}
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
	@media (prefers-reduced-motion: reduce) {
		.seek-burst,
		.seek-bubble[data-animate='true'] {
			animation: none;
		}
	}
</style>
