<script lang="ts">
	import { untrack } from 'svelte';
	import { WarningCircle } from 'phosphor-svelte';
	import VideoPlayer from '#lib/components/VideoPlayer.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { setImmersive, setOrientation } from '#lib/utils/system-insets';
	import { animeApi, describeAnimeError, toAnimeError } from './api';
	import { isAndroidProbeAvailable, probeMediaOnAndroid } from './android-probe';
	import { episodeLabel } from './format';
	import type { AnimeError, KazumiRule, MediaResolution, Road } from './types';

	let {
		ruleId,
		ruleName,
		title,
		roads,
		roadIndex = 0,
		episodeIndex = 0,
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
		onclose: () => void;
		/** Reports the episode being resolved so the grid can mark it. */
		onprogress?: (road: number, episode: number) => void;
	} = $props();

	let activeRoad = $state(0);
	let activeEpisode = $state(0);
	let status = $state<'resolving' | 'ready' | 'error'>('resolving');
	let stage = $state<'static' | 'probe'>('static');
	let media = $state<MediaResolution | null>(null);
	let error = $state<AnimeError | null>(null);
	/* A playback failure from the player itself, as opposed to a resolve failure. */
	let failure = $state<string | null>(null);
	let waited = $state(0);
	let token = 0;
	let clock: ReturnType<typeof setInterval> | null = null;
	let startedAt = 0;
	let primed = false;
	/* The rule's UA/Referer, fetched once: the probe needs them to load the page,
	   and the player needs them on every segment afterwards. */
	let ruleHeaders: Promise<{ userAgent: string; referer: string }> | null = null;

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

	async function headersFor(ruleId: string): Promise<{ userAgent: string; referer: string }> {
		ruleHeaders ??= animeApi
			.getRule(ruleId)
			.then(({ rule }) => ruleHeadersOf(rule))
			.catch(() => ({ userAgent: '', referer: '' }));
		return ruleHeaders;
	}

	/** Mirrors the backend's `media_headers`: the rule's UA, then referer or base. */
	function ruleHeadersOf(rule: KazumiRule): { userAgent: string; referer: string } {
		return {
			userAgent: rule.userAgent?.trim() ?? '',
			referer: rule.referer?.trim() || rule.baseURL?.trim() || ''
		};
	}

	/**
	 * The sniffing pass. Desktop gets a hidden Tauri webview; a phone cannot open
	 * one, so the host app runs the same sniff in its own offscreen WebView and
	 * answers through the JS bridge (`android-probe.ts`).
	 */
	async function probeEpisode(pageUrl: string): Promise<MediaResolution> {
		if (!isAndroidProbeAvailable()) return animeApi.probe(ruleId, pageUrl);
		const { userAgent, referer } = await headersFor(ruleId);
		const url = await probeMediaOnAndroid({ url: pageUrl, userAgent, referer });
		const headers: Record<string, string> = {};
		if (userAgent) headers['User-Agent'] = userAgent;
		if (referer) headers['Referer'] = referer;
		const path = url.split(/[?#]/)[0]?.toLowerCase() ?? '';
		return {
			url,
			kind: path.endsWith('.m3u8') ? 'hls' : 'native',
			strategy: 'webview',
			headers,
			pageUrl
		};
	}

	function stopClock() {
		if (clock) clearInterval(clock);
		clock = null;
	}

	function startClock() {
		stopClock();
		startedAt = Date.now();
		waited = 0;
		clock = setInterval(() => {
			waited = Math.floor((Date.now() - startedAt) / 1000);
		}, 1000);
	}

	function close() {
		token += 1;
		stopClock();
		onclose();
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
		stage = 'static';
		media = null;
		error = null;
		failure = null;
		startClock();
		onprogress?.(activeRoad, index);

		try {
			let resolution: MediaResolution;
			try {
				resolution = await animeApi.media(ruleId, url);
			} catch {
				if (request !== token) return;
				stage = 'probe';
				resolution = await probeEpisode(url);
			}
			if (request !== token) return;
			media = resolution;
			status = 'ready';
		} catch (cause) {
			if (request !== token) return;
			error = toAnimeError(cause);
			status = 'error';
		} finally {
			if (request === token) stopClock();
		}
	}

	function selectRoad(index: number) {
		if (index === activeRoad) return;
		activeRoad = index;
		activeEpisode = 0;
		void resolve(0);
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
		stopClock();
		failure = '这条线路的视频流无法播放，可以重新解析，或返回换个线路。';
	}

	function retry() {
		if (failure) {
			failure = null;
			void resolve(activeEpisode);
			return;
		}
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
		stopClock();
	});
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key !== 'Escape') return;
		/* While the film plays, the player owns Escape (it exits fullscreen). */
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
	{#if status === 'ready' && media && !failure}
		<VideoPlayer
			src={media.url}
			type={media.kind === 'hls' ? 'hls' : 'native'}
			poster=""
			title={`${title} · ${episodeName}`}
			{episodes}
			requestHeaders={media.headers}
			currentEpisodeIndex={activeEpisode}
			onEpisodeChange={handleEpisodeChange}
			onEnded={handleEnded}
			onError={handlePlayerError}
			onReturn={close}
		/>
	{:else if status === 'error' || failure}
		<div
			class="absolute inset-0 flex flex-col items-center justify-center gap-2 bg-black px-6 text-center text-white"
		>
			<div class="mb-1 grid size-12 place-items-center rounded-full bg-white/10">
				<WarningCircle size={22} aria-hidden="true" />
			</div>
			<p class="text-[15px] font-semibold">{failure ? '播放失败' : described.title}</p>
			<p class="max-w-[22rem] text-[12.5px] leading-relaxed text-white/60">
				{failure ?? described.detail}
			</p>
			{#if error?.details}
				<p class="max-w-xs font-mono text-[10px] leading-relaxed break-words text-white/35">
					{error.details}
				</p>
			{/if}
			<p class="tnum mt-1 text-[11px] text-white/35">
				{ruleName} · {road?.name ?? ''} · {episodeName}
			</p>
			<div class="mt-3 flex flex-wrap items-center justify-center gap-2">
				<button
					type="button"
					onclick={retry}
					class="press h-9 rounded-full bg-accent px-5 text-[13px] font-semibold text-accent-label shadow-float hover:brightness-105"
				>
					{failure ? '重新解析' : '重试'}
				</button>
				<button
					type="button"
					onclick={close}
					class="player-chrome press h-9 rounded-full bg-[var(--player-chrome)] px-5 text-[13px] font-medium text-white/85 hover:bg-white/14 hover:text-white"
				>
					返回结果
				</button>
			</div>
		</div>
	{:else}
		<div
			class="absolute inset-0 flex flex-col items-center justify-center gap-3 bg-black px-6 text-center text-white"
		>
			<div
				class="player-chrome grid size-12 place-items-center rounded-full bg-[var(--player-chrome)]"
			>
				<Spinner class="size-5" label="正在解析播放地址" />
			</div>
			<p class="text-[15px] font-semibold">正在解析播放地址…</p>
			<p class="max-w-[22rem] text-[12.5px] leading-relaxed text-white/55">
				{stage === 'static'
					? '先看页面里有没有现成的播放流。'
					: '站点用脚本拼接播放流，正在内嵌页面里嗅探，最多约 25 秒。'}
			</p>
			<p class="tnum text-[11px] text-white/35">
				{ruleName} · {road?.name ?? ''} · {episodeName} · 已等待 {waited} 秒
			</p>
			{#if roads.length > 1}
				<div class="mt-1 flex flex-wrap items-center justify-center gap-1.5">
					{#each roads as entry, index (entry.name + index)}
						<button
							type="button"
							onclick={() => selectRoad(index)}
							aria-pressed={index === activeRoad}
							class="press inline-flex h-9 max-w-[12rem] items-center rounded-full border px-3 text-[11.5px] font-medium transition-colors {index ===
							activeRoad
								? 'border-white/25 bg-white/15 text-white'
								: 'border-white/10 text-white/60 hover:border-white/20 hover:text-white/85'}"
						>
							<span class="truncate">{entry.name}</span>
						</button>
					{/each}
				</div>
			{/if}
			<button
				type="button"
				onclick={close}
				class="press mt-2 h-9 rounded-full border border-white/15 px-5 text-[12.5px] font-medium text-white/70 hover:border-white/25 hover:text-white"
			>
				取消
			</button>
		</div>
	{/if}
</div>
