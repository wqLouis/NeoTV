<script lang="ts">
	import { untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { toast } from 'svelte-sonner';
	import { resolve as route } from '$app/paths';
	import { goto } from '$app/navigation';
	import { isTauri } from '@tauri-apps/api/core';
	import VideoPlayer from '#lib/components/VideoPlayer.svelte';
	import EpisodeDownloadPicker from '#lib/components/EpisodeDownloadPicker.svelte';
	import { estimateHlsSize } from '#lib/utils/hls-estimate';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { historyStore } from '#lib/stores/history.svelte';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { setImmersive, setOrientation } from '#lib/utils/system-insets';
	import { animeApi, describeAnimeError, toAnimeError } from './api';
	import { episodeLabel } from './format';
	import type { AnimeError, MediaResolution, Road } from './types';

	let {
		ruleId,
		ruleName,
		title,
		roads,
		roadIndex = 0,
		episodeIndex = 0,
		subjectId,
		subjectTitle,
		subjectCover,
		onclose,
		onprogress
	}: {
		ruleId: string;
		ruleName: string;
		/** The anime's name, shown in the player's chrome. */
		title: string;
		roads: Road[];
		roadIndex?: number;
		episodeIndex?: number;
		/** The Bangumi subject the episode belongs to, for the 片库 history row. */
		subjectId?: number;
		subjectTitle?: string;
		subjectCover?: string;
		onclose: () => void;
		/** Reports the episode being resolved so the grid can mark it. */
		onprogress?: (road: number, episode: number) => void;
	} = $props();

	let activeRoad = $state(0);
	let activeEpisode = $state(0);
	let status = $state<'resolving' | 'ready' | 'error'>('resolving');
	let media = $state<MediaResolution | null>(null);
	let error = $state<AnimeError | null>(null);
	let token = 0;
	let primed = false;
	/* The last episode written to history, so re-resolving the same episode (a
	   retry, a failed static pass) never writes the same record twice. */
	let recorded = '';
	/* Roads that failed to resolve or play, so the automatic walk never bounces
	   between the same two lines. A manual pick starts a fresh survey. */
	let failedRoads = new SvelteSet<number>();

	const road = $derived(roads[activeRoad] ?? roads[0] ?? null);
	const episodes = $derived(
		road
			? road.urls.map((url, index) => ({
					episode: episodeLabel(road.identifiers, index),
					url
				}))
			: []
	);
	const episodeName = $derived(
		road ? episodeLabel(road.identifiers, activeEpisode) : `第 ${activeEpisode + 1} 集`
	);
	const described = $derived(describeAnimeError(error));

	/*
	 * Offline copy. A 番剧 stream is reached through a rule, so the download is
	 * the resolved playlist itself — query string intact — with the rule's UA
	 * and referer, or every fetch from the downloader would be refused. Only a
	 * ready HLS episode in the desktop build can be asked for; the sheet hides
	 * the action otherwise, and a browser preview never calls the command.
	 */
	const downloadTitle = $derived(subjectTitle ?? title);
	const canDownload = $derived(isTauri());
	const downloadCurrent = $derived(
		downloadsStore.find({
			title: downloadTitle,
			source: ruleName,
			episode: episodeName
		})
	);

	/* A 番剧 is watched in runs too, so the chip asks which episodes. Each one is
	   resolved through the same rule the player uses, one at a time; an episode
	   already on screen skips the walk because its media is in hand. */
	let downloadOpen = $state(false);
	let downloadBusy = $state(false);
	const pickableEpisodes = $derived(
		(road?.urls ?? []).map((_, index) => {
			const label = road ? episodeLabel(road.identifiers, index) : `第 ${index + 1} 集`;
			return {
				label,
				existing: Boolean(
					downloadsStore.find({ title: downloadTitle, source: ruleName, episode: label })
				)
			};
		})
	);
	/** The picker's footer says what the batch is doing while it resolves. */
	let downloadProgress = $state('');
	let estimatedEpisodeBytes = $state<number | null>(null);
	let estimatingSize = $state(false);
	let estimateGen = 0;

	$effect(() => {
		const url = media?.kind === 'hls' ? media.url : '';
		const headers = media?.kind === 'hls' ? media.headers : undefined;
		const gen = ++estimateGen;
		estimatedEpisodeBytes = null;
		estimatingSize = false;
		if (!downloadOpen || !url) return;
		estimatingSize = true;
		void estimateHlsSize(url, headers).then((bytes) => {
			if (gen !== estimateGen) return;
			estimatedEpisodeBytes = bytes;
			estimatingSize = false;
		});
	});

	function openDownload() {
		downloadOpen = true;
	}

	/**
	 * One episode's stream for the downloader. The static pass is cheap; when the
	 * rule builds the playlist in JavaScript it refuses, and the hidden webview
	 * sniff is the only way to the same address the player already plays. That
	 * costs up to 25 s per episode, so the picker's footer keeps saying which
	 * episode is being resolved instead of leaving the sheet silent.
	 */
	async function resolveForDownload(
		pageUrl: string,
		onProbe?: () => void
	): Promise<MediaResolution | null> {
		try {
			const resolution = await animeApi.media(ruleId, pageUrl);
			if (resolution.kind === 'hls' && resolution.url) return resolution;
		} catch (cause) {
			console.debug('[AnimePlayer] static pass refused, probing:', cause);
		}
		try {
			onProbe?.();
			const resolution = await animeApi.probe(ruleId, pageUrl);
			return resolution.kind === 'hls' && resolution.url ? resolution : null;
		} catch (cause) {
			console.warn('[AnimePlayer] probe failed:', cause);
			return null;
		}
	}

	async function queueEpisodes(indices: number[]) {
		const current = roads[activeRoad];
		if (!current || downloadBusy) return;
		downloadBusy = true;
		let queued = 0;
		let failed = 0;
		try {
			for (const [position, index] of indices.entries()) {
				const pageUrl = current.urls[index];
				const label = episodeLabel(current.identifiers, index);
				downloadProgress = `正在解析 ${position + 1}/${indices.length} · ${label}`;
				if (!pageUrl) {
					failed += 1;
					continue;
				}
				try {
					/* The episode on screen is already resolved: no second sniff. */
					const resolution =
						index === activeEpisode && media?.kind === 'hls' && media.url
							? media
							: await resolveForDownload(pageUrl, () => {
									downloadProgress = `正在嗅探 ${position + 1}/${indices.length} · ${label}`;
								});
					if (!resolution) {
						failed += 1;
						continue;
					}
					await downloadsStore.start({
						url: resolution.url,
						title: downloadTitle,
						source: ruleName,
						cover: subjectCover,
						episode: label,
						headers: resolution.headers
					});
					queued += 1;
				} catch (cause) {
					console.warn('[AnimePlayer] episode download skipped:', cause);
					failed += 1;
				}
			}
		} finally {
			downloadBusy = false;
			downloadProgress = '';
		}

		if (queued === 0) {
			toast.error('无法开始下载', {
				description: '这些集没有解析出可下载的地址，换一条线路再试。'
			});
			return;
		}
		toast.success(queued > 1 ? `已加入 ${queued} 集下载` : '已加入下载', {
			description: failed > 0 ? `${failed} 集无法解析播放地址` : downloadTitle,
			action: { label: '查看', onClick: () => goto(route('/downloads')) }
		});
	}

	/* 播放设置 lists the roads as 线路, so a failed episode is one tap from
	   another source without the player ever leaving the screen. */
	const lineOptions = $derived(
		roads.map((entry, index) => ({
			source_code: String(index),
			source_name: entry.name,
			episodes: entry.urls.length
		}))
	);

	/**
	 * The sniffing pass. Rust runs it either way: a hidden Tauri webview on
	 * desktop, the app's own offscreen WebView on a phone. The rule's UA/Referer
	 * travel inside the answer, so the player sends them with every segment.
	 */
	async function probeEpisode(pageUrl: string): Promise<MediaResolution> {
		return animeApi.probe(ruleId, pageUrl);
	}

	let lastPosition = 0;
	let lastDuration = 0;
	let lastHistoryWriteAt = 0;

	/** Saved playback position for the currently open anime episode, if not yet finished. */
	const resumePosition = $derived.by(() => {
		if (subjectId === undefined) return 0;
		const entry = historyStore.items.find(
			(item) =>
				item.id === String(subjectId) &&
				item.source === 'bangumi' &&
				(item.episode ?? null) === (episodeName || null)
		);
		if (!entry?.position || entry.position < 3) return 0;
		if (entry.duration && entry.duration > 0 && entry.position / entry.duration >= 0.96) return 0;
		return entry.position;
	});

	function flushAnimeProgress() {
		if (subjectId === undefined || lastPosition < 3 || lastDuration <= 0) return;
		const current = roads[activeRoad];
		const url = current?.urls[activeEpisode];
		if (!url) return;
		historyStore.add({
			id: String(subjectId),
			title: subjectTitle || title,
			source: 'bangumi',
			cover: subjectCover,
			episode: current ? episodeLabel(current.identifiers, activeEpisode) : undefined,
			episodeIndex: activeEpisode,
			ruleId,
			episodeUrl: url,
			position: lastPosition,
			duration: lastDuration
		});
		lastHistoryWriteAt = Date.now();
	}

	function handleTimeUpdate(currentTime: number, duration: number) {
		if (!Number.isFinite(currentTime) || !Number.isFinite(duration) || duration <= 0) return;
		lastPosition = currentTime;
		lastDuration = duration;
		if (currentTime >= 3 && Date.now() - lastHistoryWriteAt >= 8000) {
			flushAnimeProgress();
		}
	}

	function close() {
		flushAnimeProgress();
		token += 1;
		onclose();
	}

	/**
	 * Record the episode when it starts resolving, not when the player closes:
	 * quitting mid-episode still has to leave a row 片库 can resume. The movie
	 * player writes one entry per episode it opens; `recorded` is the same
	 * discipline as a guard, because a resolve can be retried or superseded.
	 */
	function recordHistory(roadPosition: number, index: number, url: string) {
		if (subjectId === undefined) return;
		const key = `${ruleId}|${url}`;
		if (recorded === key) return;
		recorded = key;
		const current = roads[roadPosition];
		historyStore.add({
			id: String(subjectId),
			title: subjectTitle || title,
			source: 'bangumi',
			cover: subjectCover,
			episode: current ? episodeLabel(current.identifiers, index) : undefined,
			episodeIndex: index,
			ruleId,
			episodeUrl: url
		});
	}

	/**
	 * The next road that has not failed yet, walking forward from the active one
	 * and wrapping once. `null` means this 番剧 has no line left to try.
	 */
	function nextRoad(): number | null {
		for (let step = 1; step < roads.length; step++) {
			const index = (activeRoad + step) % roads.length;
			if (!failedRoads.has(index)) return index;
		}
		return null;
	}

	/**
	 * A dead line is a detour, not a stop: move to the next road at the same
	 * point in the run, because 线路 differ in ordering but not in what the
	 * viewer is watching. The player itself never leaves the screen.
	 */
	function walkToNextRoad(reason: string): boolean {
		const next = nextRoad();
		if (next === null) return false;
		activeRoad = next;
		const count = roads[next]?.urls.length ?? 1;
		activeEpisode = Math.min(activeEpisode, Math.max(count - 1, 0));
		toast.error(reason, { description: `正在切换线路：${roads[next].name}` });
		void resolve(activeEpisode);
		return true;
	}

	/**
	 * Resolve one episode. The static pass is cheap and often enough; otherwise
	 * the hidden webview sniffs the real stream (25 s on the Rust side). Every
	 * resolution carries a token so a cancelled or superseded one never writes
	 * to state.
	 */
	async function resolve(index: number) {
		const current = roads[activeRoad];
		const url = current?.urls[index];
		if (!url) return;

		const request = ++token;
		activeEpisode = index;
		status = 'resolving';
		media = null;
		error = null;
		onprogress?.(activeRoad, index);
		recordHistory(activeRoad, index, url);

		try {
			let resolution: MediaResolution;
			try {
				resolution = await animeApi.media(ruleId, url);
			} catch {
				if (request !== token) return;
				resolution = await probeEpisode(url);
			}
			if (request !== token) return;
			media = resolution;
			status = 'ready';
		} catch (cause) {
			if (request !== token) return;
			error = toAnimeError(cause);
			failedRoads.add(activeRoad);
			/* Another 线路 is the first answer, before the viewer has to read an
			   error at all. Only an exhausted list earns the report. */
			if (walkToNextRoad('这条线路解析失败')) return;
			status = 'error';
			const described = describeAnimeError(error);
			toast.error(described.title, { description: '所有线路都解析不了，可以重试或换一条线路。' });
		}
	}

	/**
	 * 播放设置 is the switch: a road change starts at its first episode, and
	 * re-picking the same road or episode retries it. Nothing here unmounts the
	 * player, so the chrome never disappears between attempts.
	 */
	function pickRoad(index: number) {
		const next = Math.min(Math.max(index, 0), Math.max(roads.length - 1, 0));
		if (next !== activeRoad) {
			activeRoad = next;
			activeEpisode = 0;
		}
		/* A manual pick overrides the automatic walk: forget the lines that
		   failed, so a later error starts its own survey again. */
		failedRoads = new SvelteSet();
		void resolve(activeEpisode);
	}

	function pickEpisode(index: number) {
		failedRoads = new SvelteSet();
		void resolve(index);
	}

	function handleEnded() {
		const current = roads[activeRoad];
		if (!current) return;
		if (activeEpisode < current.urls.length - 1) void resolve(activeEpisode + 1);
	}

	function handleEpisodeChange(_episode: { episode: string; url: string }, index: number) {
		if (index === activeEpisode) return;
		pickEpisode(index);
	}

	function handlePlayerError(message: string) {
		console.error('[AnimePlayer] playback error:', message);
		failedRoads.add(activeRoad);
		if (walkToNextRoad('这条线路放不了')) return;
		toast.error('所有线路都无法播放', {
			description: '可以重试，或在播放设置里换一条线路。'
		});
	}

	function handleSourceChange(source: { source_code: string }) {
		const index = Number(source.source_code);
		if (!Number.isFinite(index) || index === activeRoad) return;
		pickRoad(index);
	}

	function portal(node: HTMLElement) {
		/*
		 * The shell's sidebar, toolbar and rails sit in their own stacking contexts,
		 * so a fixed overlay inside the page's scroll body would still paint under
		 * them. Body is the only ancestor above every one of those contexts.
		 */
		document.body.appendChild(node);
		return {
			destroy() {
				node.remove();
			}
		};
	}

	$effect(() => {
		setImmersive(true);
		setOrientation(settingsStore.landscapeOnPlay ? 'landscape' : 'auto');
		return () => {
			setImmersive(false);
			setOrientation('auto');
		};
	});

	$effect(() => {
		if (primed) return;
		primed = true;
		untrack(() => {
			/* One snapshot, no polling: the sheet only needs to know whether
			   this episode is already in the folder. */
			void downloadsStore.ensureLoaded();
			if (roads.length === 0) {
				error = { code: 'no_results', message: '这条结果没有可播放的剧集' };
				status = 'error';
				return;
			}
			activeRoad = Math.min(Math.max(roadIndex, 0), roads.length - 1);
			const count = roads[activeRoad]?.urls.length ?? 1;
			activeEpisode = Math.min(Math.max(episodeIndex, 0), Math.max(count - 1, 0));
			void resolve(activeEpisode);
		});
	});

	$effect(() => () => {
		token += 1;
	});
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key !== 'Escape') return;
		/* The player owns Escape while a film is up (it exits fullscreen); before
		   that it is the way back out. */
		if (status === 'ready') return;
		event.preventDefault();
		close();
	}}
/>

<div
	use:portal
	class="fixed inset-0 z-[100] bg-black"
	role="dialog"
	aria-modal="true"
	aria-label="番剧播放"
>
	<VideoPlayer
		src={media?.url ?? ''}
		type={media?.kind === 'hls' ? 'hls' : 'native'}
		poster={subjectCover ?? ''}
		initialPosition={resumePosition}
		title={`${title} · ${episodeName}`}
		{episodes}
		requestHeaders={media?.headers ?? {}}
		currentEpisodeIndex={activeEpisode}
		onTimeUpdate={handleTimeUpdate}
		onEpisodeChange={handleEpisodeChange}
		onEnded={handleEnded}
		onError={handlePlayerError}
		onReturn={close}
		resolving={status === 'resolving'}
		failureMessage={status === 'error' ? described.title : null}
		onRetry={() => {
			failedRoads = new SvelteSet();
			void resolve(activeEpisode);
		}}
		availableSources={lineOptions}
		currentSourceIndex={activeRoad}
		onSourceChange={handleSourceChange}
		onDownload={canDownload ? openDownload : undefined}
		downloadStarted={Boolean(downloadCurrent)}
	/>

	<EpisodeDownloadPicker
		bind:open={downloadOpen}
		title={downloadTitle}
		cover={subjectCover || ''}
		summary={road ? `${road.name} · 共 ${road.urls.length} 集` : ''}
		sources={roads.map((r, i) => ({
			id: String(i),
			label: r.name,
			detail: `${r.urls.length} 集`
		}))}
		selectedSourceId={String(activeRoad)}
		onSourceChange={(id) => {
			const idx = Number(id);
			if (!Number.isNaN(idx) && idx !== activeRoad) {
				pickRoad(idx);
			}
		}}
		episodes={pickableEpisodes}
		{estimatedEpisodeBytes}
		{estimatingSize}
		busyText={downloadProgress || '正在加入下载…'}
		onconfirm={queueEpisodes}
	/>
</div>
