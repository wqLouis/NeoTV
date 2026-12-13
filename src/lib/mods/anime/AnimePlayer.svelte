<script lang="ts">
	import { untrack } from 'svelte';
	import VideoPlayer from '#lib/components/VideoPlayer.svelte';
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
	/* A playback failure from the player itself, as opposed to a resolve failure. */
	let failure = $state<string | null>(null);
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
	 * The failed stage's own pickers, handed to the player so nothing unmounts:
	 * the same roads and episodes the sheet offered, with callbacks that
	 * re-resolve in place. Leaving the player stays the secondary action.
	 */
	const recovery = $derived.by(() => {
		if (status !== 'error' && !failure) return null;
		return {
			title: failure ? '这条线路放不了' : described.title,
			detail: failure ?? described.detail,
			lines: roads.map((entry, index) => ({
				id: String(index),
				label: entry.name,
				meta: `${entry.urls.length} 集`,
				active: index === activeRoad
			})),
			episodes: episodes.map((entry, index) => ({
				id: String(index),
				label: entry.episode,
				active: index === activeEpisode
			})),
			onLine: (id: string) => pickRoad(Number(id)),
			onEpisode: (id: string) => pickEpisode(Number(id)),
			onRetry: road ? retry : undefined,
			onLeave: close,
			leaveLabel: '返回片源'
		};
	});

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
		failure = null;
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
		}
	}

	/**
	 * Recovery pickers. Both stay inside the player: a road change starts at its
	 * first episode, re-picking the same road or episode retries it, and
	 * `resolve` clears the failure, so the panel gives way to the waiting line.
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
		token += 1;
		failure = '视频流没有响应，换一条线路或重新选集。';
	}

	function retry() {
		failure = null;
		void resolve(activeEpisode);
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
		/* While the film plays, the player owns Escape (it exits fullscreen);
		   on the recovery panel it is the way back out. */
		if (status === 'ready' && !failure) return;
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
		poster=""
		title={`${title} · ${episodeName}`}
		{episodes}
		requestHeaders={media?.headers ?? {}}
		currentEpisodeIndex={activeEpisode}
		onEpisodeChange={handleEpisodeChange}
		onEnded={handleEnded}
		onError={handlePlayerError}
		onReturn={close}
		resolving={status === 'resolving'}
		{recovery}
	/>
</div>
