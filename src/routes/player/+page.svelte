<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { onMount, onDestroy, tick } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { setImmersive, setOrientation } from '#lib/utils/system-insets';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { historyStore } from '#lib/stores/history.svelte';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { parsePlayUrl, getVideoDetail } from '#lib/api/search';
	import VideoPlayer from '#lib/components/VideoPlayer.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import EpisodeDownloadPicker from '#lib/components/EpisodeDownloadPicker.svelte';
	import { estimateHlsSize } from '#lib/utils/hls-estimate';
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
	let failedSources = new SvelteSet<string>();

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

	let lastPosition = 0;
	let lastDuration = 0;
	let lastHistoryWriteAt = 0;

	async function writeHistory(
		id: string,
		videoTitle: string,
		source: string,
		videoCover: string,
		episode?: string,
		episodeIdx?: number,
		position?: number,
		duration?: number
	) {
		historyStore.add({
			id,
			title: videoTitle,
			source,
			cover: videoCover,
			episode,
			episodeIndex: episodeIdx,
			position,
			duration
		});
	}

	function flushPlaybackProgress() {
		const id = page.url.searchParams.get('id') || '';
		const source = page.url.searchParams.get('source') || '';
		if (!id || !source || lastPosition < 3 || lastDuration <= 0) return;
		const ep = episodes[currentEpisodeIndex];
		void writeHistory(
			id,
			title,
			source,
			cover,
			ep?.episode,
			episodes.length > 0 ? currentEpisodeIndex : undefined,
			lastPosition,
			lastDuration
		);
		lastHistoryWriteAt = Date.now();
	}

	let unlistenBackButton: UnlistenFn | null = null;

	/*
	 * Downloading an episode asks the Rust walker to fetch the same playlist the
	 * player is already reading, so the address handed over is the episode's
	 * own — before `fetch_media_url` rewrote it — with the source list and the
	 * fragment stripped exactly as the player strips them.
	 */
	function episodeUrl(episode: { url: string } | undefined): string {
		const raw = episode?.url ?? page.url.searchParams.get('url') ?? '';
		return raw.split('$$$')[0].split('#')[0].trim();
	}
	const downloadUrl = $derived(episodeUrl(episodes[currentEpisodeIndex]));
	const canDownload = $derived(isTauri() && /m3u8/i.test(downloadUrl));
	const sourceCode = $derived(page.url.searchParams.get('source'));
	const downloadCurrent = $derived(
		downloadsStore.find({
			title,
			source: sourceCode,
			episode: episodes[currentEpisodeIndex]?.episode ?? null
		})
	);

	/* A series is watched in runs, so the picker asks which episodes; a film has
	   exactly one, and asking would be a page for a single row. */
	let downloadOpen = $state(false);
	let downloadBusy = $state(false);
	let estimatedEpisodeBytes = $state<number | null>(null);
	let estimatingSize = $state(false);
	let estimateGen = 0;

	$effect(() => {
		const sample = episodes[currentEpisodeIndex] ?? episodes[0];
		const url = sample ? episodeUrl(sample) : '';
		const gen = ++estimateGen;
		estimatedEpisodeBytes = null;
		estimatingSize = false;
		if (!downloadOpen || !url || !/m3u8/i.test(url)) return;
		estimatingSize = true;
		void estimateHlsSize(url).then((bytes) => {
			if (gen !== estimateGen) return;
			estimatedEpisodeBytes = bytes;
			estimatingSize = false;
		});
	});
	const pickableEpisodes = $derived(
		episodes.map((episode) => ({
			label: episode.episode || '正片',
			existing: Boolean(
				downloadsStore.find({ title, source: sourceCode, episode: episode.episode ?? null })
			)
		}))
	);

	function openDownload() {
		downloadOpen = true;
	}

	/**
	 * Queues the chosen episodes. The Rust downloader runs two at a time and
	 * keeps the rest queued, so handing it a whole season is safe; anything that
	 * is not an HLS playlist is skipped instead of failing the batch.
	 */
	async function queueEpisodes(indices: number[]) {
		if (downloadBusy) return;
		downloadBusy = true;
		let queued = 0;
		let failed = 0;
		try {
			for (const index of indices) {
				const episode = episodes[index];
				const url = episodeUrl(episode);
				if (!episode || !/m3u8/i.test(url)) {
					failed += 1;
					continue;
				}
				try {
					await downloadsStore.start({
						url,
						title: title || '未命名影片',
						source: sourceCode ?? undefined,
						cover: cover || undefined,
						episode: episode.episode
					});
					queued += 1;
				} catch (cause) {
					console.error('[Player] download_start failed:', cause);
					failed += 1;
				}
			}
		} finally {
			downloadBusy = false;
		}

		if (queued === 0) {
			toast.error('无法开始下载', { description: '这些集没有可以直接下载的播放列表。' });
			return;
		}
		toast.success(queued > 1 ? `已加入 ${queued} 集下载` : '已加入下载', {
			description: failed > 0 ? `${failed} 集没有可下载的播放列表` : title,
			action: { label: '查看', onClick: () => goto(resolve('/downloads')) }
		});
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
			/* The line the address names may not be the first one 播放设置 lists, so
			   the walk starts from the line actually being played. */
			const sourcePosition = availableSources.findIndex((entry) => entry.source_code === source);
			if (sourcePosition >= 0) currentSourceIndex = sourcePosition;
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
		failedSources = new SvelteSet();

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
					if (overlaySubject) {
						playerSrc = '';
						showSourceOverlay = true;
					} else {
						goBack();
					}
				}
			});
		}

		window.addEventListener('popstate', handleBackNavigation);

		await loadVideoDetail();
	});

	onDestroy(() => {
		flushPlaybackProgress();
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
		flushPlaybackProgress();
		currentEpisodeIndex = index;
		initialPosition = 0;
		lastPosition = 0;
		lastDuration = 0;
		loading = true;
		error = null;
		/* A new episode gets its own survey: a line that failed episode 3 may
		   still have episode 4. */
		failedSources = new SvelteSet();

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

	/*
	 * Switching lines is the player's own job: the failure is reported on the
	 * film, and the next line is tried underneath. A line that cannot even be
	 * read counts as failed too, so one broken endpoint never stops the walk.
	 */
	async function switchSource(source: AvailableSource): Promise<boolean> {
		const vodId = source.vod_id;
		const sourceCode = source.source_code;
		if (!vodId) return false;

		const idx = availableSources.findIndex((s) => s.source_code === sourceCode);
		if (idx === -1) return false;
		currentSourceIndex = idx;
		loading = true;
		error = null;

		try {
			const detail = await getVideoDetail(vodId, sourceCode);
			const video = detail?.list?.[0];
			if (!video) return false;

			const parsedEpisodes = parsePlayUrl(video.vod_play_url);
			if (parsedEpisodes.length === 0) return false;

			episodes = parsedEpisodes;
			const targetIndex = Math.min(currentEpisodeIndex, parsedEpisodes.length - 1);
			currentEpisodeIndex = Math.max(0, targetIndex);
			const chosen = parsedEpisodes[currentEpisodeIndex];
			const processed = await processVideoUrl(chosen.url);
			playerSrc = processed.url;
			playerType = processed.type;

			await writeHistory(
				vodId,
				video.vod_name,
				sourceCode,
				video.vod_pic,
				chosen.episode || `第${currentEpisodeIndex + 1}集`,
				currentEpisodeIndex
			);
			return true;
		} catch (cause) {
			console.error('[Player] source switch failed:', cause);
			return false;
		} finally {
			loading = false;
		}
	}

	/**
	 * Walk the source list until a line actually plays. The failed set is the
	 * memory that keeps the walk from bouncing between the same two lines; the
	 * surface never leaves the film while it happens.
	 */
	async function failover(): Promise<boolean> {
		for (;;) {
			const next = availableSources.find((entry) => !failedSources.has(entry.source_code));
			if (!next) return false;
			if (await switchSource(next)) return true;
			failedSources.add(next.source_code);
		}
	}

	function handleTimeUpdate(currentTime: number, duration: number) {
		if (!Number.isFinite(currentTime) || !Number.isFinite(duration) || duration <= 0) return;
		lastPosition = currentTime;
		lastDuration = duration;
		const now = Date.now();
		if (currentTime >= 3 && now - lastHistoryWriteAt >= 8000) {
			flushPlaybackProgress();
		}
	}

	function handleEnded() {
		if (autoplayEnabled && currentEpisodeIndex < episodes.length - 1) {
			const nextIndex = currentEpisodeIndex + 1;
			handleEpisodeSelect(episodes[nextIndex], nextIndex);
		}
	}

	/*
	 * A dead line moves to the next one without a detour: the viewer asked for
	 * this film, not for its source list. The old card and the source sheet both
	 * used to take the whole surface away; now the failure is a chip on the film
	 * and the transport stays live. When every line has failed the pick is
	 * theirs again — but in 播放设置, not in a sheet over the player.
	 */
	function handlePlayerError(errorMsg: string) {
		console.error('[Player] Playback error:', errorMsg);
		const current = availableSources[currentSourceIndex];
		if (current) failedSources.add(current.source_code);
		if (availableSources.length === 0) {
			toast.error('播放失败', { description: '可以重试，或返回换一个片源。' });
			return;
		}
		const remaining = availableSources.filter((entry) => !failedSources.has(entry.source_code));
		if (remaining.length > 0) {
			toast.error('播放失败，正在切换线路…', { description: remaining[0].source_name });
			void failover().then((switched) => {
				if (!switched) {
					toast.error('所有线路都无法播放', {
						description: '可以重试，或在播放设置里换一条线路。'
					});
				}
			});
			return;
		}
		toast.error('所有线路都无法播放', { description: '可以重试，或在播放设置里换一条线路。' });
	}

	/* A pick from 播放设置 is the viewer overriding the automatic walk: forget the
	   lines that failed, so a later error starts its own survey again. */
	function pickSource(source: { source_code: string; [key: string]: unknown }) {
		const entry = availableSources.find((item) => item.source_code === source.source_code);
		if (!entry) return;
		failedSources = new SvelteSet();
		void switchSource(entry).then((ok) => {
			if (!ok) toast.error('这条线路无法播放', { description: '换一条线路再试。' });
		});
	}

	/** Retry the same episode, or the whole detail load when nothing played yet. */
	async function retryResolve() {
		error = null;
		loading = true;
		failedSources = new SvelteSet();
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
		if (playerSrc && overlaySubject) {
			playerSrc = '';
			showSourceOverlay = true;
		}
	}

	function switchNextSource() {
		if (availableSources.length <= 1) return;
		const nextIndex = (currentSourceIndex + 1) % availableSources.length;
		const next = availableSources[nextIndex];
		if (next) pickSource({ source_code: next.source_code });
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
		failureMessage={error}
		onEpisodeChange={handleEpisodeSelect}
		onTimeUpdate={handleTimeUpdate}
		onEnded={handleEnded}
		onError={handlePlayerError}
		onReturn={goBack}
		{availableSources}
		onSourceChange={pickSource}
		onNextSource={availableSources.length > 1 ? switchNextSource : undefined}
		onRetry={retryResolve}
		onDownload={canDownload ? openDownload : undefined}
		downloadStarted={Boolean(downloadCurrent)}
	/>
</div>

<VideoSourceOverlay
	item={overlaySubject}
	open={showSourceOverlay}
	onOpenChange={(open) => (showSourceOverlay = open)}
	onPlay={handleOverlayPlay}
/>

<EpisodeDownloadPicker
	bind:open={downloadOpen}
	title={title || '未命名影片'}
	{cover}
	summary={availableSources[currentSourceIndex]?.source_name
		? `${availableSources[currentSourceIndex].source_name} · 共 ${episodes.length} 集`
		: `共 ${episodes.length} 集`}
	episodes={pickableEpisodes}
	{estimatedEpisodeBytes}
	{estimatingSize}
	onconfirm={queueEpisodes}
/>
