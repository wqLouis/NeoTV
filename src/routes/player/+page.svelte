<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { onMount, onDestroy, tick } from 'svelte';
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { setImmersive, setOrientation } from '#lib/utils/system-insets';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { historyStore } from '#lib/stores/history.svelte';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { downloadErrorMessage } from '#lib/api/downloads';
	import { parsePlayUrl, getVideoDetail } from '#lib/api/search';
	import VideoPlayer from '#lib/components/VideoPlayer.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import { toast } from 'svelte-sonner';
	import type { DoubanSubject } from '#lib/api/douban';

	interface AvailableSource {
		source_code: string;
		vod_id: string;
		vod_name: string;
		source_name: string;
		vod_pic?: string;
	}

	let title = $state('');
	let cover = $state('');
	let initialPosition = $state(0);
	let episodes = $state<{ episode: string; url: string }[]>([]);
	let currentEpisodeIndex = $state(0);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let autoplayEnabled = $state(true);
	let containerEl: HTMLDivElement;

	let playerType: 'native' | 'hls' = $state('native');
	let playerSrc: string = $state('');
	let isDesktop = $state(true);
	let showSourceOverlay = $state(false);
	let overlaySubject = $state<DoubanSubject | null>(null);
	let availableSources = $state<AvailableSource[]>([]);
	let currentSourceIndex = $state(0);

	/* Sources this episode has already failed on, so the automatic retry walks
	   forward instead of bouncing between the same two. */
	let failedSources = new Set<string>();

	function isMobileDevice(): boolean {
		if (typeof navigator === 'undefined') return true;

		const uaData = (navigator as Navigator & { userAgentData?: { mobile?: boolean } })
			.userAgentData;
		if (uaData?.mobile !== undefined) return uaData.mobile;

		return navigator.maxTouchPoints > 1 && /android|iphone|ipad|ipod/i.test(navigator.userAgent);
	}

	async function processVideoUrl(url: string): Promise<{ type: 'native' | 'hls'; url: string }> {
		const urlClean = url.split('$$$')[0].split('#')[0].trim();
		const isM3U8 = urlClean.toLowerCase().includes('.m3u8') || urlClean.includes('m3u8');

		if (!isM3U8) {
			return { type: 'native', url: urlClean };
		}

		try {
			if (!isTauri()) return { type: 'hls', url: urlClean };
			const result = await invoke<{
				url: string;
				content_type: string;
				is_m3u8: boolean;
				processed_content: string | null;
			}>('fetch_media_url', { url: urlClean, adFiltering: settingsStore.adFilteringEnabled });

			return { type: 'hls', url: result.url };
		} catch (e) {
			console.warn('[Player] Rust failed to process M3U8, using hls.js fallback:', e);
			return { type: 'hls', url: urlClean };
		}
	}

	async function writeHistory(
		id: string,
		videoTitle: string,
		source: string,
		videoCover: string,
		episode?: string,
		episodeIdx?: number
	) {
		historyStore.add({
			id,
			title: videoTitle,
			source,
			cover: videoCover,
			episode,
			episodeIndex: episodeIdx
		});
	}

	let unlistenBackButton: UnlistenFn | null = null;

	/*
	 * Downloading an episode asks the Rust walker to fetch the same playlist the
	 * player is already reading, so the address handed over is the episode's
	 * own — before `fetch_media_url` rewrote it — with the source list and the
	 * fragment stripped exactly as the player strips them.
	 */
	const downloadUrl = $derived.by(() => {
		const raw = episodes[currentEpisodeIndex]?.url ?? page.url.searchParams.get('url') ?? '';
		return raw.split('$$$')[0].split('#')[0].trim();
	});
	const canDownload = $derived(isTauri() && /m3u8/i.test(downloadUrl));
	const downloadCurrent = $derived(
		downloadsStore.find({
			title,
			source: page.url.searchParams.get('source'),
			episode: episodes[currentEpisodeIndex]?.episode ?? null
		})
	);
	let downloadBusy = $state(false);

	async function downloadEpisode() {
		/* Already queued, running or on disk: the chip is a way to the list, not a
		   second copy of the same episode. */
		if (downloadCurrent) {
			goto(resolve('/downloads'));
			return;
		}
		if (downloadBusy || !canDownload) return;
		downloadBusy = true;
		try {
			await downloadsStore.start({
				url: downloadUrl,
				title: title || '未命名影片',
				source: page.url.searchParams.get('source') ?? undefined,
				cover: cover || undefined,
				episode: episodes[currentEpisodeIndex]?.episode
			});
			toast.success('已加入下载', {
				description: episodes[currentEpisodeIndex]?.episode,
				action: { label: '查看', onClick: () => goto(resolve('/downloads')) }
			});
		} catch (e) {
			console.error('[Player] download_start failed:', e);
			toast.error('无法开始下载', { description: downloadErrorMessage(e) });
		} finally {
			downloadBusy = false;
		}
	}

	async function loadVideoDetail() {
		const params = page.url.searchParams;
		const id = params.get('id');
		const source = params.get('source');
		const directUrl = params.get('url');
		const epIdx = params.get('episodeIndex');
		const searchQuery = params.get('search');
		const positionParam = params.get('position');

		title = params.get('title') || '视频播放';
		cover = params.get('cover') || '';

		if (epIdx) currentEpisodeIndex = parseInt(epIdx, 10);
		if (positionParam) initialPosition = parseFloat(positionParam);

		if (searchQuery) {
			overlaySubject = {
				id: id || searchQuery,
				title: decodeURIComponent(searchQuery),
				cover: cover || '',
				cover_url: cover || '',
				rate: '',
				score: '',
				types: [],
				regions: []
			};
			showSourceOverlay = true;
			loading = false;
			return;
		}

		if (directUrl) {
			const processed = await processVideoUrl(decodeURIComponent(directUrl));
			playerSrc = processed.url;
			playerType = processed.type;
			loading = false;
			return;
		}

		if (id && source) {
			try {
				const detail = await getVideoDetail(id, source);
				if (detail?.list?.[0]) {
					const video = detail.list[0];
					title = video.vod_name || title;
					cover = video.vod_pic || cover;

					await writeHistory(id, title, source, cover);

					const parsedEpisodes = parsePlayUrl(video.vod_play_url);
					if (parsedEpisodes.length > 0) {
						episodes = parsedEpisodes;
						if (currentEpisodeIndex >= episodes.length) {
							currentEpisodeIndex = 0;
						}
						const processed = await processVideoUrl(episodes[currentEpisodeIndex].url);
						playerSrc = processed.url;
						playerType = processed.type;
					} else {
						error = '该视频暂无播放地址';
					}
				} else {
					error = '无法获取视频详情';
				}
			} catch (e) {
				console.error('Failed to load video detail:', e);
				error = '加载视频详情失败';
			}
		} else {
			error = '缺少视频ID或来源信息';
		}

		loading = false;
	}

	async function handleOverlayPlay(params: {
		id: string;
		source: string;
		title: string;
		sources: AvailableSource[];
	}) {
		availableSources = params.sources;
		const idx = params.sources.findIndex((s) => s.source_code === params.source);
		if (idx >= 0) currentSourceIndex = idx;
		showSourceOverlay = false;
		error = null;

		try {
			const detail = await getVideoDetail(params.id, params.source);
			if (detail?.list?.[0]) {
				const video = detail.list[0];
				title = video.vod_name || params.title;
				cover = video.vod_pic || '';

				await writeHistory(params.id, title, params.source, cover);

				const parsedEpisodes = parsePlayUrl(video.vod_play_url);
				if (parsedEpisodes.length > 0) {
					episodes = parsedEpisodes;
					currentEpisodeIndex = 0;
					const processed = await processVideoUrl(episodes[0].url);
					playerSrc = processed.url;
					playerType = processed.type;
				} else {
					error = '该视频暂无播放地址';
				}
			} else {
				error = '无法获取视频详情';
			}
		} catch (e) {
			console.error('Failed to load from overlay:', e);
			error = '加载视频详情失败';
		}
	}

	/*
	 * Landscape while the picture is on screen, upright everywhere else. The
	 * source sheet and the error card are pages, not video, and the setting lets
	 * the user keep the phone the way they hold it. The host ignores this off
	 * Android, so the browser preview and the desktop build are untouched.
	 */
	$effect(() => {
		const watching = Boolean(playerSrc) && !showSourceOverlay && settingsStore.landscapeOnPlay;
		setOrientation(watching ? 'landscape' : 'auto');
	});

	onMount(async () => {
		/* Video is the one screen that earns immersive mode (Android: hide the
		   system bars only while the content is full-screen). */
		setImmersive(true);
		autoplayEnabled = settingsStore.autoplayEnabled;
		isDesktop = !isMobileDevice();

		const storedSources = sessionStorage.getItem('availableSources');
		if (storedSources) {
			try {
				availableSources = JSON.parse(storedSources);
			} catch {
				availableSources = [];
			}
		}

		/* One snapshot, no polling: the player only needs to know whether this
		   episode is already in the folder. */
		void downloadsStore.ensureLoaded();

		if (isTauri()) {
			unlistenBackButton = await listen('navigate', () => {
				if (playerSrc && !showSourceOverlay) {
					playerSrc = '';
					showSourceOverlay = true;
				}
			});
		}

		window.addEventListener('popstate', handleBackNavigation);

		await loadVideoDetail();
	});

	onDestroy(() => {
		if (unlistenBackButton) {
			unlistenBackButton();
		}
		window.removeEventListener('popstate', handleBackNavigation);
		setImmersive(false);
		setOrientation('auto');
		playerSrc = '';
		invoke('preloader_stop').catch(() => {});
	});

	async function handleEpisodeSelect(episode: { episode: string; url: string }, index: number) {
		currentEpisodeIndex = index;
		loading = true;
		error = null;

		const processed = await processVideoUrl(episode.url);
		playerSrc = processed.url;
		playerType = processed.type;

		const id = page.url.searchParams.get('id') || '';
		historyStore.add({
			id,
			title,
			source: page.url.searchParams.get('source') || '',
			cover,
			episode: episode.episode,
			episodeIndex: index
		});

		loading = false;
	}

	async function handleSourceChange(source: {
		source_code: string;
		vod_id?: string;
		vod_name?: string;
	}) {
		const vodId = source.vod_id;
		const sourceCode = source.source_code;
		if (!vodId) return;

		const idx = availableSources.findIndex((s) => s.source_code === sourceCode);
		if (idx === -1) return;
		currentSourceIndex = idx;
		loading = true;
		error = null;

		try {
			const detail = await getVideoDetail(vodId, sourceCode);
			if (detail?.list?.[0]) {
				const video = detail.list[0];
				const parsedEpisodes = parsePlayUrl(video.vod_play_url);
				episodes = parsedEpisodes;
				currentEpisodeIndex = 0;

				if (episodes.length > 0) {
					const processed = await processVideoUrl(episodes[0].url);
					playerSrc = processed.url;
					playerType = processed.type;
				} else {
					error = '该视频暂无播放地址';
				}

				await writeHistory(
					vodId,
					video.vod_name,
					sourceCode,
					video.vod_pic,
					episodes[0]?.episode || '第1集',
					0
				);
			} else {
				error = '无法获取视频详情';
			}
		} catch (e) {
			console.error('Failed to load source:', e);
			error = '切换源失败';
		}

		loading = false;
	}

	function handleTimeUpdate() {}

	function handleEnded() {
		if (autoplayEnabled && currentEpisodeIndex < episodes.length - 1) {
			const nextIndex = currentEpisodeIndex + 1;
			handleEpisodeSelect(episodes[nextIndex], nextIndex);
		}
	}

	/*
	 * A dead line moves to the next one without a detour: the viewer asked for
	 * this film, not for its source list. Only when every source has failed does
	 * the sheet come back, so the pick is theirs again.
	 */
	function handlePlayerError(errorMsg: string) {
		console.error('[Player] Playback error:', errorMsg);
		const current = availableSources[currentSourceIndex];
		if (current) failedSources.add(current.source_code);
		const remaining = availableSources.filter((entry) => !failedSources.has(entry.source_code));
		if (remaining.length > 0) {
			const next = remaining[0];
			toast.error('播放失败，尝试切换源…');
			void handleSourceChange({ source_code: next.source_code, vod_id: next.vod_id });
			return;
		}
		toast.error('所有源均无法播放');
		playerSrc = '';
		showSourceOverlay = true;
	}

	/* A pick from 播放设置 is the viewer overriding the automatic walk: forget the
	   lines that failed, so a later error starts its own survey again. */
	function pickSource(source: { source_code: string; [key: string]: unknown }) {
		const entry = availableSources.find((item) => item.source_code === source.source_code);
		if (!entry) return;
		failedSources = new Set();
		void handleSourceChange(entry);
	}

	/** Retry the same episode, or the whole detail load when nothing played yet. */
	async function retryResolve() {
		error = null;
		loading = true;
		const episode = episodes[currentEpisodeIndex];
		if (episode) {
			/* Clearing the address first makes even a retry of the same URL a new
			   source, so the stage rebuilds its pipeline instead of sitting on the
			   failed one. */
			playerSrc = '';
			await tick();
			const processed = await processVideoUrl(episode.url);
			playerSrc = processed.url;
			playerType = processed.type;
			loading = false;
			return;
		}
		await loadVideoDetail();
	}

	function goBack() {
		if (window.history.length > 1) {
			window.history.back();
		} else {
			goto(resolve('/'));
		}
	}

	function handleBackNavigation() {
		if (playerSrc) {
			playerSrc = '';
			showSourceOverlay = true;
		}
	}
</script>

<div class="fixed inset-0 z-[100] bg-black" bind:this={containerEl}>
	<VideoPlayer
		src={playerSrc}
		type={playerType}
		autoplay={autoplayEnabled}
		poster={cover}
		{initialPosition}
		{title}
		{episodes}
		{currentEpisodeIndex}
		{currentSourceIndex}
		showFullscreenButton={isDesktop}
		resolving={loading}
		onEpisodeChange={handleEpisodeSelect}
		onTimeUpdate={handleTimeUpdate}
		onEnded={handleEnded}
		onError={handlePlayerError}
		onReturn={goBack}
		{availableSources}
		onSourceChange={pickSource}
		onDownload={canDownload ? downloadEpisode : undefined}
		downloadStarted={Boolean(downloadCurrent)}
	/>
</div>

<VideoSourceOverlay
	item={overlaySubject}
	open={showSourceOverlay}
	onOpenChange={(open) => (showSourceOverlay = open)}
	onPlay={handleOverlayPlay}
/>
