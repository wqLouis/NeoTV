<script lang="ts">
	import { untrack } from 'svelte';
	import { toast } from 'svelte-sonner';
	import { resolve as route } from '$app/paths';
	import { goto } from '$app/navigation';
	import { isTauri } from '@tauri-apps/api/core';
	import VideoPlayer from '#lib/components/VideoPlayer.svelte';
	import { downloadErrorMessage } from '#lib/api/downloads';
	import EpisodeDownloadPicker from '#lib/components/EpisodeDownloadPicker.svelte';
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
	   resolved through the same rule the player uses, one at a time: the static
	   pass only — a probe is 25s per episode, which is not something a batch of
	   twelve should be asked to sit through. */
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

	function openDownload() {
		if ((road?.urls.length ?? 0) <= 1) {
			if (media?.kind === 'hls' && media.url) void downloadCurrentEpisode();
			else downloadOpen = true;
			return;
		}
		downloadOpen = true;
	}

	/** The episode already on screen needs no resolve: its media is in hand. */
	async function downloadCurrentEpisode() {
		if (!media || media.kind !== 'hls') return;
		try {
			await downloadsStore.start({
				url: media.url,
				title: downloadTitle,
				source: ruleName,
				cover: subjectCover,
				episode: episodeName,
				headers: media.headers
			});
			toast.success('已加入下载', {
				description: episodeName,
				action: { label: '查看', onClick: () => goto(route('/downloads')) }
			});
		} catch (cause) {
			console.error('[AnimePlayer] download_start failed:', cause);
			toast.error('无法开始下载', { description: downloadErrorMessage(cause) });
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
					const resolution = await animeApi.media(ruleId, pageUrl);
					if (resolution.kind !== 'hls' || !resolution.url) {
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
				description: '这些集需要先播放一次才能嗅探到地址，或换一条线路。'
			});
			return;
		}
		toast.success(queued > 1 ? `已加入 ${queued} 集下载` : '已加入下载', {
			description: failed > 0 ? `${failed} 集需要先播放一次才能取得地址` : downloadTitle,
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

	function close() {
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
			status = 'error';
			const described = describeAnimeError(error);
			toast.error(described.title, { description: '换一条线路或重新选集再试。' });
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
		void resolve(activeEpisode);
	}

	function pickEpisode(index: number) {
		void resolve(index);
	}

	function handleEnded() {
		const current = roads[activeRoad];
		if (!current) return;
		if (activeEpisode < current.urls.length - 1) void resolve(activeEpisode + 1);
	}

	function handleEpisodeChange(_episode: { episode: string; url: string }, index: number) {
		if (index === activeEpisode) return;
		void resolve(index);
	}

	function handlePlayerError(message: string) {
		console.error('[AnimePlayer] playback error:', message);
		toast.error('这条线路放不了', { description: '在播放设置里换一条线路。' });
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
		title={`${title} · ${episodeName}`}
		{episodes}
		requestHeaders={media?.headers ?? {}}
		currentEpisodeIndex={activeEpisode}
		onEpisodeChange={handleEpisodeChange}
		onEnded={handleEnded}
		onError={handlePlayerError}
		onReturn={close}
		resolving={status === 'resolving'}
		availableSources={lineOptions}
		currentSourceIndex={activeRoad}
		onSourceChange={handleSourceChange}
		onDownload={canDownload ? openDownload : undefined}
		downloadStarted={Boolean(downloadCurrent)}
	/>

	<EpisodeDownloadPicker
		bind:open={downloadOpen}
		title={downloadTitle}
		summary={road ? `${road.name} · 共 ${road.urls.length} 集` : ''}
		episodes={pickableEpisodes}
		busyText={downloadProgress || '正在加入下载…'}
		onconfirm={queueEpisodes}
	/>
</div>
