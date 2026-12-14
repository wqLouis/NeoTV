<script lang="ts">
	import { goto, beforeNavigate } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { search, type SearchResult } from '#lib/api/search';
	import { fetchSubjectAbstract, type DoubanAbstract, type DoubanSubject } from '#lib/api/douban';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { favouritesStore } from '#lib/stores/favourites.svelte';
	import {
		getAllSpeedCache,
		loadSpeedCacheFromDisk,
		measureSource,
		saveSpeedCacheToDisk,
		type SpeedTestResult
	} from '#lib/utils/speedTest';
	import { SvelteMap } from 'svelte/reactivity';
	import type { RawGroup, ScoredSource, SearchGroup } from '#lib/utils/ranking';
	import { groupByNameAndTags, sortGroupsByScore } from '#lib/utils/ranking';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { Play } from 'phosphor-svelte';
	import { X } from 'phosphor-svelte';
	import { Heart } from 'phosphor-svelte';
	import { FilmSlate } from 'phosphor-svelte';
	import { CaretDown } from 'phosphor-svelte';
	import { DownloadSimple } from 'phosphor-svelte';
	import { WarningCircle } from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import { MORPH, morph } from '#lib/utils/morph';
	import { slide } from 'svelte/transition';
	import { scrollEdge } from '#lib/actions/scroll-edge';
	import { disclosure } from '#lib/utils/motion';
	import ExpandableText from '#lib/ui/ExpandableText.svelte';
	import { downloadEpisodes, resolveEpisodes, type Episode } from '#lib/utils/download-title';
	import { estimateHlsSize } from '#lib/utils/hls-estimate';
	import EpisodeDownloadPicker, {
		type PickableEpisode,
		type PickableSource
	} from '#lib/components/EpisodeDownloadPicker.svelte';
	import { downloadErrorMessage } from '#lib/api/downloads';

	interface AvailableSource {
		source_code: string;
		vod_id: string;
		vod_name: string;
		source_name: string;
		vod_pic?: string;
	}

	interface Props {
		item: DoubanSubject | null;
		open?: boolean;
		onOpenChange?: (open: boolean) => void;
		onPlay?: (params: {
			id: string;
			source: string;
			title: string;
			sources: AvailableSource[];
		}) => void;
	}

	let { item, open = $bindable(false), onOpenChange, onPlay }: Props = $props();

	let currentNetworkId = $state('default');
	let dialogEl = $state<HTMLDialogElement | null>(null);
	let loading = $state(false);
	let failed = $state(false);
	let measuring = $state(false);
	let groupedResults = $state<SearchGroup[]>([]);
	const speedCache = new SvelteMap<string, SpeedTestResult>();
	let selectedDescription = $state('');
	/* Douban's abstract endpoint fills the metadata the list APIs omit. */
	let abstract = $state<DoubanAbstract | null>(null);
	/* Extra sources stay hidden until the viewer asks to switch lines. */
	let sourcesOpen = $state(false);
	/* The fuzzy tail of a title search starts folded. */
	let foldOpen = $state(false);

	/* Kept so measured speeds can re-rank the list without searching again. */
	let rawGroups: RawGroup[] = [];
	let lastQuery = '';
	let lastIsMovie = false;
	let lastTags: string[] = [];
	let bodyFade = $state({ start: false, end: false });

	async function getNetworkId(): Promise<string> {
		try {
			if (!isTauri()) return 'default';
			return await invoke<string>('get_network_id');
		} catch {
			return 'default';
		}
	}

	async function loadCache() {
		currentNetworkId = await getNetworkId();
		await loadSpeedCacheFromDisk(currentNetworkId);
		speedCache.clear();
		for (const result of getAllSpeedCache()) speedCache.set(result.source_id, result);
	}

	/**
	 * Probe every source that has no cached speed yet, three at a time, and
	 * re-rank as each result lands so the list fills in live.
	 */
	async function measureSources(results: { source_code: string }[]) {
		if (!isTauri()) return;
		const codes = [...new Set(results.map((result) => result.source_code))];
		const queue = codes.filter((code) => !speedCache.has(code));
		if (queue.length === 0) return;
		measuring = true;

		const customUrlFor = (code: string) =>
			code.startsWith('custom_')
				? (settingsStore.customApis[Number(code.slice('custom_'.length))]?.api ?? null)
				: null;

		const worker = async () => {
			for (let code = queue.shift(); code; code = queue.shift()) {
				const customUrl = customUrlFor(code);
				const result = await measureSource(customUrl ? 'custom' : code, customUrl ?? undefined);
				if (!result) continue;
				speedCache.set(code, result);
				if (rawGroups.length > 0) {
					groupedResults = sortGroupsByScore(
						rawGroups,
						speedCache,
						lastQuery,
						lastIsMovie,
						lastTags
					);
				}
			}
		};

		await Promise.all(Array.from({ length: Math.min(3, queue.length) }, worker));
		measuring = false;
		await saveCache();
	}

	async function saveCache() {
		await saveSpeedCacheToDisk(currentNetworkId);
	}

	const meta = $derived.by(() => {
		const types = (abstract?.types?.length ? abstract.types : (item?.types ?? [])).filter(
			(type) => !['热门', '最新', '豆瓣高分', '经典'].includes(type)
		);
		return [
			abstract?.year,
			...types.slice(0, 2),
			...(abstract?.regions?.length
				? abstract.regions.slice(0, 1)
				: (item?.regions ?? []).slice(0, 1)),
			abstract?.duration
		]
			.filter((part): part is string => Boolean(part))
			.join(' · ');
	});
	const directors = $derived(
		abstract?.directors?.length ? abstract.directors : (item?.director ?? [])
	);
	const cast = $derived(abstract?.actors?.length ? abstract.actors : (item?.actors ?? []));
	const score = $derived(abstract?.rate || item?.rate || item?.score || '');
	const creditsLine = $derived(
		[
			directors.length > 0 ? `导演 ${directors.slice(0, 2).join(' / ')}` : '',
			cast.length > 0 ? `主演 ${cast.slice(0, 3).join(' / ')}` : ''
		]
			.filter(Boolean)
			.join(' · ')
	);

	async function loadAbstract(id: string) {
		abstract = null;
		const detail = await fetchSubjectAbstract(id);
		if (item?.id === id) abstract = detail;
	}

	let isFavorited = $derived(
		item ? favouritesStore.items.some((f) => f.id === item.id && f.source === 'douban') : false
	);

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		const cleanup = enableLightDismissFallback(dialog);
		return cleanup;
	});

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		if (open) {
			showDialog(dialog);
			/* Park focus on the panel. Left to the browser, the sheet opened with a
			   focus ring on 关闭, which reads as a highlighted action the viewer
			   never chose. Tab still reaches every control. */
			dialog.querySelector<HTMLElement>('[data-panel]')?.focus({ preventScroll: true });
		} else {
			hideDialog(dialog);
		}
	});

	$effect(() => {
		if (open && item) {
			sourcesOpen = false;
			loadCache();
			searchSources(item.title);
			void loadAbstract(item.id);
		} else if (!open) {
			saveCache();
			rawGroups = [];
			/* Clear after the sheet has faded out, so nothing snaps mid-exit. */
			const timer = setTimeout(() => {
				if (open) return;
				groupedResults = [];
				abstract = null;
				loading = false;
				sourcesOpen = false;
			}, 240);
			return () => clearTimeout(timer);
		}
	});

	// Set while an intentional navigation to the player is in progress. Reactive
	// because the panel drops its morph name the moment the player takes over.
	let navigatingToPlayer = $state(false);

	beforeNavigate((navigation) => {
		if (open && !navigatingToPlayer) {
			navigation.cancel();
			handleClose();
		}
	});

	function normalizeTitle(value: string): string {
		return value.toLowerCase().replace(/[\s·・:：\-—_~!！?？,，.。'"“”‘’《》()（）[\]【】]/g, '');
	}

	/*
	 * Search is fuzzy: 泥面人 also returns 蝙蝠侠无极限. Only a group whose name
	 * contains the chosen title is this film; the rest is a foldable tail.
	 */
	const wantedTitle = $derived(normalizeTitle(item?.title ?? lastQuery ?? ''));
	const primaryGroups = $derived(
		groupedResults.filter((group) => normalizeTitle(group.name).includes(wantedTitle))
	);
	const otherGroups = $derived(
		groupedResults.filter((group) => !normalizeTitle(group.name).includes(wantedTitle))
	);
	/* With no exact-title rows there is nothing to fold them behind. */
	const foldExpanded = $derived(foldOpen || primaryGroups.length === 0);
	const bestGroup = $derived(primaryGroups[0] ?? groupedResults[0] ?? null);
	const bestSource = $derived(bestGroup?.sources[0] ?? null);
	const totalLineCount = $derived(
		groupedResults.reduce((sum, group) => sum + group.sources.length, 0)
	);

	/* Emphasis is earned: only a list actually ranked by measured speeds may
	   tint its first line or call it 最快. */
	const speedRanked = $derived(
		groupedResults.length > 0 &&
			groupedResults.every((group) => speedCache.has(group.sources[0].result.source_code))
	);
	const listState = $derived.by(() => {
		if (loading || groupedResults.length === 0) return '';
		if (measuring) return '正在测速…';
		return speedCache.size > 0 ? '已按速度排序' : '';
	});

	function cleanDescription(raw: string): string {
		const text = raw
			.replace(/<br\s*\/?>/gi, '\n')
			.replace(/<\/(p|div)>/gi, '\n')
			.replace(/<[^>]+>/g, '')
			.replace(/&nbsp;|&#160;/gi, ' ')
			.replace(/&amp;/gi, '&')
			.replace(/&(?:[a-z]+|#\d+);/gi, ' ')
			.replace(/[ \t\u3000]+/g, ' ')
			.replace(/\n{3,}/g, '\n\n')
			.trim();
		/* Placeholder copy some sources return instead of a synopsis. */
		if (!text || /^(暂无|无简介|no\s*(introduction|summary))/i.test(text)) return '';
		return text;
	}

	async function searchSources(query: string) {
		loading = true;
		failed = false;
		groupedResults = [];
		selectedDescription = '';
		foldOpen = false;

		const isMovieSearch =
			item?.types?.some((t) => t.includes('电影') || t.includes('film')) ?? false;
		const searchTags = item?.types ?? [];

		try {
			const results = await search(
				query,
				settingsStore.selectedApis,
				settingsStore.customApis,
				settingsStore.yellowFilterEnabled,
				settingsStore.commentaryFilterEnabled
			);

			/*
			 * Search is fuzzy — "我不是药神" also returns 我不是食神 / 我不是股神 —
			 * so only an identically-titled source may describe this film, and even
			 * then the longest usable paragraph wins over the first one.
			 */
			const wanted = normalizeTitle(query);
			const candidates = results
				.filter((result) => normalizeTitle(result.vod_name ?? '') === wanted)
				.map((result) => cleanDescription(result.vod_content ?? ''))
				.filter((text) => text.length > 60)
				.sort((a, b) => b.length - a.length);
			selectedDescription = candidates[0] ?? '';

			rawGroups = groupByNameAndTags(results);
			lastQuery = query;
			lastIsMovie = isMovieSearch;
			lastTags = searchTags;
			groupedResults = sortGroupsByScore(rawGroups, speedCache, query, isMovieSearch, searchTags);
			void measureSources(results);
		} catch (error) {
			console.error('[Sources] Search failed:', error);
			failed = true;
		} finally {
			loading = false;
		}
	}

	/* Detailed download configuration dialog state: opens immediately on click
	   so the viewer can switch lines within the group and confirm episodes. */
	let downloadingGroup = $state<string | null>(null);
	/* Offline copies are a native-only affordance; the browser preview has no
	   filesystem to write to. */
	const canDownload = isTauri();

	let pickerOpen = $state(false);
	let pickerLoading = $state(false);
	let pickerLoadingText = $state('正在解析线路集数…');
	let pickerError = $state('');
	let pickerGroup = $state<SearchGroup | null>(null);
	let pickerSelectedSourceId = $state('');
	let pickerLine = $state<Episode[]>([]);
	let pickerEstimatedBytes = $state<number | null>(null);
	let pickerEstimatingSize = $state(false);
	let pickerEpisodeCache: Record<string, Episode[]> = {};
	let pickerGeneration = 0;
	let pickerSizeGeneration = 0;

	$effect(() => {
		const sampleUrl = pickerLine[0]?.url;
		const gen = ++pickerSizeGeneration;
		pickerEstimatedBytes = null;
		pickerEstimatingSize = false;
		if (!pickerOpen || !sampleUrl) return;
		pickerEstimatingSize = true;
		void estimateHlsSize(sampleUrl).then((bytes) => {
			if (gen !== pickerSizeGeneration) return;
			pickerEstimatedBytes = bytes;
			pickerEstimatingSize = false;
		});
	});

	function pickerSourceKey(s: ScoredSource): string {
		return `${s.result.source_code}:${s.result.vod_id}`;
	}

	const pickerSources = $derived<PickableSource[]>(
		(pickerGroup?.sources ?? []).map((s) => ({
			id: pickerSourceKey(s),
			label: s.result.source_name || s.result.source_code,
			detail:
				s.result.vod_remarks ||
				(s.speedMs != null && s.speedMs < Infinity ? `${Math.round(s.speedMs)}ms` : undefined)
		}))
	);

	const pickerSource = $derived(
		pickerGroup?.sources.find((s) => pickerSourceKey(s) === pickerSelectedSourceId)?.result ??
			pickerGroup?.sources[0]?.result ??
			null
	);

	const pickerEpisodes = $derived<PickableEpisode[]>(
		pickerLine.map((episode) => ({
			label: episode.episode,
			existing: Boolean(
				pickerGroup &&
				pickerSource &&
				downloadsStore.find({
					title: pickerGroup.name,
					source: pickerSource.source_code,
					episode: episode.episode
				})
			)
		}))
	);

	const pickerSummary = $derived.by(() => {
		if (!pickerGroup) return '';
		const parts: string[] = [];
		if (pickerGroup.year) parts.push(pickerGroup.year);
		if (pickerSource?.vod_remarks) parts.push(pickerSource.vod_remarks);
		return parts.join(' · ');
	});

	async function loadPickerSource(source: ScoredSource, gen: number) {
		const key = pickerSourceKey(source);
		pickerSelectedSourceId = key;
		pickerError = '';

		const cached = pickerEpisodeCache[key];
		if (cached) {
			pickerLine = cached;
			pickerLoading = false;
			return;
		}

		pickerLoading = true;
		pickerLoadingText = `正在解析「${source.result.source_name || source.result.source_code}」…`;
		pickerLine = [];
		try {
			const eps = await resolveEpisodes(source.result);
			if (gen !== pickerGeneration || pickerSelectedSourceId !== key) return;
			pickerEpisodeCache[key] = eps;
			pickerLine = eps;
		} catch (cause) {
			if (gen !== pickerGeneration || pickerSelectedSourceId !== key) return;
			pickerError = downloadErrorMessage(cause);
		} finally {
			if (gen === pickerGeneration && pickerSelectedSourceId === key) {
				pickerLoading = false;
			}
		}
	}

	async function downloadGroup(group: SearchGroup) {
		if (!group.sources[0]) return;
		const gen = ++pickerGeneration;
		downloadingGroup = group.id;
		pickerGroup = group;
		pickerEpisodeCache = {};
		pickerLine = [];
		pickerError = '';
		pickerLoading = true;
		pickerLoadingText = '正在解析可下载的线路…';
		pickerSelectedSourceId = pickerSourceKey(group.sources[0]);
		pickerOpen = true;

		try {
			await downloadsStore.ensureLoaded();
			for (const scored of group.sources) {
				if (gen !== pickerGeneration || !pickerOpen) return;
				const key = pickerSourceKey(scored);
				pickerSelectedSourceId = key;
				try {
					const eps = await resolveEpisodes(scored.result);
					if (gen !== pickerGeneration || !pickerOpen) return;
					pickerEpisodeCache[key] = eps;
					if (eps.length > 0) {
						pickerLine = eps;
						pickerLoading = false;
						return;
					}
				} catch (cause) {
					console.warn('[Sources] line could not be resolved:', scored.result.source_code, cause);
					pickerEpisodeCache[key] = [];
				}
			}
			/* None had HLS playlists; stay on the first line and let the sheet report it. */
			pickerSelectedSourceId = pickerSourceKey(group.sources[0]);
			pickerLine = [];
			pickerLoading = false;
			pickerError = '这组线路暂时没有可直接下载的播放列表';
		} catch (cause) {
			if (gen !== pickerGeneration) return;
			console.error('[Sources] download failed:', cause);
			pickerLoading = false;
			pickerError = downloadErrorMessage(cause);
		} finally {
			downloadingGroup = null;
		}
	}

	async function queueLine(
		group: SearchGroup,
		source: SearchResult,
		episodes: Episode[],
		indices: number[]
	) {
		const result = await downloadEpisodes({
			title: group.name,
			cover: group.cover || source.vod_pic,
			source,
			episodes,
			indices
		});
		if (result.queued === 0 && result.existing === 0) {
			toast.error('无法开始下载', { description: '这些集没有可下载的播放列表。' });
			return;
		}
		const started = result.queued + result.existing;
		toast.success(result.queued > 1 ? `已加入 ${result.queued} 集下载` : '已加入下载', {
			description:
				result.failed > 0
					? `${group.name} · ${result.failed} 集没有可下载的播放列表`
					: `${group.name} · ${started} 集`,
			action: { label: '查看', onClick: () => void goto(resolve('/library?tab=downloads')) }
		});
	}

	/* A row and its 备用线路 chips are different lines of the same film, so each
	   chip plays the line it names instead of the best-ranked one again. */
	function handlePlay(group: SearchGroup, source: ScoredSource | undefined = group.sources[0]) {
		if (!source) return;
		const bestSource = source;
		const availableSources: AvailableSource[] = group.sources.map((s) => ({
			source_code: s.result.source_code,
			vod_id: s.result.vod_id,
			vod_name: s.result.vod_name,
			source_name: s.result.source_name,
			vod_pic: s.result.vod_pic
		}));

		sessionStorage.setItem('availableSources', JSON.stringify(availableSources));
		open = false;
		onOpenChange?.(false);

		if (onPlay) {
			onPlay({
				id: bestSource.result.vod_id,
				source: bestSource.result.source_code,
				title: group.name,
				sources: availableSources
			});
			return;
		}

		navigatingToPlayer = true;
		const query = [
			`id=${encodeURIComponent(bestSource.result.vod_id)}`,
			`source=${encodeURIComponent(bestSource.result.source_code)}`,
			`title=${encodeURIComponent(group.name)}`
		].join('&');
		/* The sheet is the surface the player grows out of, so the route change
		   joins the same snapshot instead of cross-fading behind a black screen. */
		void morph(async () => {
			await goto(resolve(`/player?${query}`));
		});
	}

	function handleClose() {
		open = false;
		onOpenChange?.(false);
	}

	function handleToggleFavorite() {
		if (!item) return;
		if (favouritesStore.has(item.id, 'douban')) {
			favouritesStore.remove(item.id, 'douban');
			toast.success('已取消收藏');
		} else {
			favouritesStore.add({
				id: item.id,
				title: item.title,
				cover: item.cover_url || item.cover,
				source: 'douban'
			});
			toast.success('已加入收藏');
		}
	}

	function signalStrength(ms: number | undefined): number {
		if (ms === undefined) return 0;
		if (ms < 800) return 4;
		if (ms < 2000) return 3;
		if (ms < 4000) return 2;
		return 1;
	}

	function signalTone(level: number, ms: number | undefined): string {
		if (!ms) return 'bg-label-4';
		if (level >= 3) return 'bg-good';
		if (level === 2) return 'bg-warn';
		return 'bg-bad';
	}

	function formatSpeed(ms: number | undefined): string {
		if (ms === undefined) return '';
		return ms < 1000 ? `${Math.round(ms)}ms` : `${(ms / 1000).toFixed(1)}s`;
	}
</script>

<dialog
	bind:this={dialogEl}
	data-sheet
	closedby="any"
	aria-label={item ? `${item.title} 详情与线路` : '影片详情'}
	onclose={handleClose}
	class="m-auto max-h-[min(44rem,calc(var(--app-h)-2rem))] w-[min(40rem,calc(var(--app-w)-2rem))] max-w-none max-sm:m-0 max-sm:h-[var(--app-h)] max-sm:max-h-none max-sm:w-[var(--app-w)]"
>
	{#if item}
		<div
			class="glass-strong relative flex max-h-[min(44rem,calc(var(--app-h)-2rem))] flex-col overflow-hidden rounded-[20px] text-label focus-visible:outline-none max-sm:h-full max-sm:max-h-none max-sm:rounded-none"
			style:view-transition-name={navigatingToPlayer ? '' : MORPH.surface}
			data-panel
			tabindex="-1"
		>
			<!-- Full-sheet living cinema aurora behind Liquid Glass -->
			{#if item.cover_url || item.cover}
				<div
					class="sheet-ambient pointer-events-none absolute inset-0 overflow-hidden"
					aria-hidden="true"
				>
					<div class="sheet-aurora-layer">
						<CachedImage
							src={item.cover_url || item.cover}
							alt=""
							class="sheet-aurora-art size-full object-cover"
							referer="https://movie.douban.com/"
							lazy={false}
						/>
					</div>
					<div class="sheet-aurora-veil"></div>
					<div class="sheet-specular"></div>
				</div>
			{/if}

			<!-- Floating close button -->
			<button
				type="button"
				aria-label="关闭"
				onclick={() => dialogEl && hideDialog(dialogEl)}
				class="press glass absolute top-3.5 right-3.5 z-20 grid size-8 place-items-center rounded-full text-label-2 transition-colors hover:text-label max-sm:top-[max(0.75rem,var(--safe-top))] pointer-coarse:size-11"
			>
				<X size={15} weight="bold" aria-hidden="true" />
			</button>

			<!-- Single unified scroll container -->
			<div
				class="custom-scroll relative z-10 min-h-0 flex-1 overflow-y-auto overscroll-contain"
				use:scrollEdge={{ onchange: (state) => (bodyFade = state) }}
			>
				<!-- Ambient cinema hero header: centered poster stage on mobile, horizontal on sm+ -->
				<div
					class="relative px-5 pt-5 pb-5 max-sm:pt-[max(2.25rem,calc(var(--safe-top)+1.5rem))] sm:px-6 sm:pt-6"
				>
					<div
						class="relative flex flex-col items-center text-center sm:flex-row sm:items-start sm:gap-5 sm:pr-10 sm:text-left"
					>
						<!-- Poster with soft backlit color halo -->
						<div class="relative shrink-0">
							{#if item.cover_url || item.cover}
								<div
									class="sheet-ambient pointer-events-none absolute -inset-3 -z-10 overflow-hidden rounded-[24px] opacity-50 blur-2xl saturate-180 dark:opacity-65"
									aria-hidden="true"
								>
									<CachedImage
										src={item.cover_url || item.cover}
										alt=""
										class="size-full object-cover"
										referer="https://movie.douban.com/"
										lazy={false}
									/>
								</div>
							{/if}
							<div
								class="aspect-2/3 w-40 overflow-hidden rounded-[16px] bg-fill-2 shadow-float outline-1 -outline-offset-1 outline-black/10 sm:w-28 sm:rounded-tile dark:outline-white/10"
								style:view-transition-name={navigatingToPlayer ? '' : MORPH.poster}
							>
								{#if item.cover_url || item.cover}
									<CachedImage
										src={item.cover_url || item.cover}
										alt={item.title}
										class="size-full object-cover"
										referer="https://movie.douban.com/"
										lazy={false}
									/>
								{:else}
									<div class="grid size-full place-items-center text-label-4">
										<FilmSlate class="size-7" aria-hidden="true" />
									</div>
								{/if}
							</div>
						</div>

						<div class="mt-4 w-full min-w-0 flex-1 sm:mt-0 sm:pt-0.5">
							<div class="flex flex-wrap items-center justify-center gap-2 sm:justify-start">
								{#if score}
									<span
										class="tnum inline-flex items-center rounded-full bg-accent-soft px-2.5 py-0.5 text-footnote font-semibold text-accent-text"
									>
										豆瓣 {score}
									</span>
								{/if}
								{#if meta}
									<span class="text-footnote text-label-2">{meta}</span>
								{/if}
							</div>

							<h2 class="mt-2 text-title-1 text-balance text-label sm:mt-1.5 sm:text-title-2">
								{item.title}
							</h2>

							{#if creditsLine}
								<p title={creditsLine} class="mt-1.5 line-clamp-2 text-footnote text-label-2">
									{creditsLine}
								</p>
							{/if}

							<!-- Primary action row: full-width hero Play CTA on mobile, inline on sm+ -->
							<div
								class="mt-5 flex flex-col gap-2.5 sm:mt-4 sm:flex-row sm:flex-wrap sm:items-center sm:gap-2"
							>
								<button
									type="button"
									disabled={loading || !bestGroup}
									onclick={() => bestGroup && handlePlay(bestGroup)}
									class="press inline-flex h-12 w-full items-center justify-center gap-2 rounded-full bg-accent px-5 text-headline font-semibold text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.38),0_8px_22px_-8px_rgba(0,0,0,0.45)] transition-[filter,opacity] hover:brightness-105 disabled:opacity-45 sm:h-9 sm:w-auto sm:gap-1.5 sm:px-4.5 sm:text-body"
								>
									{#if loading}
										<span
											data-spinner
											class="size-4 animate-spin rounded-full border-2 border-accent-label/30 border-t-accent-label sm:size-3.5"
											aria-hidden="true"
										></span>
										<span>正在查找线路…</span>
									{:else}
										<Play size={15} weight="fill" class="sm:size-3.5" aria-hidden="true" />
										<span>立即播放</span>
									{/if}
								</button>

								<div class="flex items-center gap-2 sm:contents">
									<button
										type="button"
										aria-pressed={isFavorited}
										onclick={handleToggleFavorite}
										class="press glass inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-full px-3.5 text-subhead font-medium text-label transition-colors hover:bg-fill-2 sm:h-9 sm:flex-none"
									>
										<Heart
											size={15}
											weight={isFavorited ? 'fill' : 'regular'}
											class={isFavorited ? 'text-accent-text' : 'text-label-2'}
											aria-hidden="true"
										/>
										<span>{isFavorited ? '已收藏' : '收藏'}</span>
									</button>

									{#if canDownload && bestGroup}
										<button
											type="button"
											onclick={() => void downloadGroup(bestGroup)}
											disabled={downloadingGroup !== null}
											aria-label={`下载 ${bestGroup.name}`}
											title="下载"
											class="press glass inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-full px-3.5 text-subhead font-medium text-label-2 transition-colors hover:text-label disabled:opacity-40 sm:grid sm:size-9 sm:flex-none sm:place-items-center sm:px-0"
										>
											{#if downloadingGroup === bestGroup.id}
												<span
													data-spinner
													class="size-3.5 animate-spin rounded-full border-[1.5px] border-label-4 border-t-label-2"
													aria-hidden="true"
												></span>
											{:else}
												<DownloadSimple size={15} aria-hidden="true" />
												<span class="sm:hidden">下载</span>
											{/if}
										</button>
									{/if}
								</div>
							</div>
						</div>
					</div>
				</div>

				<!-- Content body: Synopsis first, extra sources tucked behind a quiet disclosure -->
				<div class="space-y-4 px-5 pb-[max(1.5rem,var(--safe-bottom))] sm:px-6">
					{#if selectedDescription || abstract?.quote}
						<section class="space-y-3 border-t border-sep/60 pt-4">
							{#if selectedDescription}
								<ExpandableText text={selectedDescription} />
							{/if}
							{#if abstract?.quote}
								<blockquote
									class="rounded-tile bg-fill/70 px-3.5 py-2.5 text-footnote leading-relaxed text-label-2"
								>
									“{abstract.quote.content}”
									{#if abstract.quote.author}
										<footer class="mt-1 text-caption text-label-3">
											— {abstract.quote.author}
										</footer>
									{/if}
								</blockquote>
							{/if}
						</section>
					{/if}

					<!-- Quiet line-status bar & on-demand source switcher -->
					<section class="border-t border-sep/60 pt-3.5">
						{#if loading}
							<div class="flex items-center gap-2 py-1 text-footnote text-label-3" aria-busy="true">
								<span
									data-spinner
									class="size-3 animate-spin rounded-full border-[1.5px] border-label-4 border-t-label-2"
									aria-hidden="true"
								></span>
								<span>正在自动匹配最快线路…</span>
							</div>
						{:else if groupedResults.length === 0}
							<div
								class="flex items-center justify-between gap-3 rounded-tile bg-fill/50 px-3.5 py-3"
							>
								<div class="flex min-w-0 items-center gap-2.5">
									<span
										class="grid size-8 shrink-0 place-items-center rounded-full bg-fill-2 text-label-2"
									>
										{#if failed}
											<WarningCircle size={16} aria-hidden="true" />
										{:else}
											<FilmSlate size={16} aria-hidden="true" />
										{/if}
									</span>
									<div class="min-w-0">
										<p class="text-subhead font-medium text-label">
											{failed ? '片源查询失败' : '暂无可用线路'}
										</p>
										<p class="truncate text-footnote text-label-3">
											{failed ? '检查网络连接后重试' : '可以重试或在搜索页手动查找'}
										</p>
									</div>
								</div>
								<button
									type="button"
									onclick={() => searchSources(item!.title)}
									class="press shrink-0 rounded-full bg-fill-2 px-3.5 py-1.5 text-footnote font-medium text-label hover:bg-fill-3 pointer-coarse:min-h-10"
								>
									重试
								</button>
							</div>
						{:else}
							<div class="flex flex-wrap items-center justify-between gap-2">
								<div class="flex min-w-0 items-center gap-2 text-footnote text-label-2">
									{#if bestSource}
										<span
											class="size-2 shrink-0 rounded-full {signalTone(
												signalStrength(bestSource.speedMs),
												bestSource.speedMs
											)}"
											aria-hidden="true"
										></span>
										<span class="truncate">
											{speedRanked ? '已选最快线路' : '默认线路'} · {bestSource.result.source_name}
										</span>
										{#if bestSource.speedMs !== undefined}
											<span class="tnum shrink-0 text-label-3">
												{formatSpeed(bestSource.speedMs)}
											</span>
										{:else if measuring}
											<span class="shrink-0 text-label-3">测速中…</span>
										{/if}
									{/if}
								</div>

								{#if totalLineCount > 1 || groupedResults.length > 1}
									<button
										type="button"
										aria-expanded={sourcesOpen}
										onclick={() => (sourcesOpen = !sourcesOpen)}
										class="press inline-flex h-7 shrink-0 items-center gap-1 rounded-full bg-fill px-3 text-footnote font-medium text-label-2 transition-colors hover:bg-fill-2 hover:text-label pointer-coarse:h-10"
									>
										<span>{sourcesOpen ? '收起线路' : `切换线路 (${totalLineCount})`}</span>
										<CaretDown
											size={10}
											weight="bold"
											class="transition-[rotate] duration-(--dur-2) ease-(--ease-standard) {sourcesOpen
												? 'rotate-180'
												: ''}"
											aria-hidden="true"
										/>
									</button>
								{/if}
							</div>

							{#if sourcesOpen}
								<div class="mt-3" transition:slide={disclosure()}>
									{#if listState}
										<p class="mb-2 text-caption text-label-3">{listState}</p>
									{/if}
									<ul class="space-y-2.5">
										{#each primaryGroups as group, index (group.id)}
											{@render sourceGroupCard(group, index === 0 && speedRanked)}
										{/each}

										{#if otherGroups.length > 0}
											<li class="pt-0.5">
												<button
													type="button"
													aria-expanded={foldExpanded}
													onclick={() => (foldOpen = !foldOpen)}
													class="press flex w-full items-center gap-2 rounded-control px-2 py-1.5 text-left text-footnote font-medium text-label-2 transition-colors hover:bg-fill/60 hover:text-label pointer-coarse:min-h-11"
												>
													<span>其他相似结果</span>
													<span class="tnum text-label-3">{otherGroups.length}</span>
													<CaretDown
														size={11}
														weight="bold"
														class="ml-auto shrink-0 text-label-3 transition-[rotate] duration-(--dur-2) ease-(--ease-standard) {foldExpanded
															? 'rotate-180'
															: ''}"
														aria-hidden="true"
													/>
												</button>
												{#if foldExpanded}
													<ul class="mt-2 space-y-2.5" transition:slide={disclosure()}>
														{#each otherGroups as group (group.id)}
															{@render sourceGroupCard(group, false)}
														{/each}
													</ul>
												{/if}
											</li>
										{/if}
									</ul>
								</div>
							{/if}
						{/if}
					</section>
				</div>
			</div>

			<div
				class="edge-fade edge-fade-t top-0"
				style="--edge-color: var(--bg-elev)"
				data-visible={bodyFade.start}
				aria-hidden="true"
			></div>
			<div
				class="edge-fade edge-fade-b bottom-0"
				style="--edge-color: var(--bg-elev)"
				data-visible={bodyFade.end}
				aria-hidden="true"
			></div>
		</div>
	{/if}
</dialog>

<EpisodeDownloadPicker
	bind:open={pickerOpen}
	title={pickerGroup?.name || item?.title || '未命名影片'}
	cover={pickerGroup?.cover || pickerSource?.vod_pic || item?.cover || ''}
	summary={pickerSummary}
	sources={pickerSources}
	selectedSourceId={pickerSelectedSourceId}
	onSourceChange={(id) => {
		const target = pickerGroup?.sources.find((s) => pickerSourceKey(s) === id);
		if (target) void loadPickerSource(target, ++pickerGeneration);
	}}
	episodes={pickerEpisodes}
	loading={pickerLoading}
	loadingText={pickerLoadingText}
	error={pickerError}
	estimatedEpisodeBytes={pickerEstimatedBytes}
	estimatingSize={pickerEstimatingSize}
	onconfirm={async (indices) => {
		if (pickerGroup && pickerSource) {
			await queueLine(pickerGroup, pickerSource, pickerLine, indices);
		}
	}}
/>

{#snippet sourceGroupCard(group: SearchGroup, emphasized: boolean)}
	<li class="rounded-tile border border-sep/70 bg-fill/45 p-3">
		<div class="mb-2 flex items-center justify-between gap-2">
			<div class="flex min-w-0 items-baseline gap-2">
				<p title={group.name} class="truncate text-subhead font-semibold text-label">
					{group.name}
				</p>
				{#if group.year}
					<span class="tnum shrink-0 text-caption text-label-3">{group.year}</span>
				{/if}
			</div>
			{#if canDownload}
				<button
					type="button"
					onclick={() => void downloadGroup(group)}
					disabled={downloadingGroup !== null}
					aria-label={`下载 ${group.name}`}
					title="下载"
					class="press grid size-7 shrink-0 place-items-center rounded-full text-label-3 transition-colors hover:bg-fill-2 hover:text-label disabled:opacity-40 pointer-coarse:size-10"
				>
					{#if downloadingGroup === group.id}
						<span
							data-spinner
							class="size-3 animate-spin rounded-full border-[1.5px] border-label-4 border-t-label-2"
							aria-hidden="true"
						></span>
					{:else}
						<DownloadSimple size={14} aria-hidden="true" />
					{/if}
				</button>
			{/if}
		</div>

		<div class="flex flex-wrap gap-1.5">
			{#each group.sources as scored, idx (scored.result.source_code + '-' + scored.result.vod_id)}
				{@const fastest = emphasized && idx === 0}
				{@const level = signalStrength(scored.speedMs)}
				<button
					type="button"
					onclick={() => handlePlay(group, scored)}
					aria-label={`用 ${scored.result.source_name} 播放 ${group.name}`}
					class="press inline-flex min-h-8 max-w-full items-center gap-1.5 rounded-full px-3 py-1 text-footnote font-medium transition-colors pointer-coarse:min-h-11 {fastest
						? 'bg-accent-soft text-accent-text hover:brightness-105'
						: 'bg-fill text-label-2 hover:bg-fill-2 hover:text-label'}"
				>
					<span
						class="size-1.5 shrink-0 rounded-full {signalTone(level, scored.speedMs)}"
						aria-hidden="true"
					></span>
					<span class="truncate">{scored.result.source_name}</span>
					{#if fastest}
						<span class="shrink-0 text-caption-2 font-semibold">最快</span>
					{/if}
					{#if scored.speedMs !== undefined}
						<span class="tnum shrink-0 text-caption opacity-70">
							{formatSpeed(scored.speedMs)}
						</span>
					{/if}
				</button>
			{/each}
		</div>
	</li>
{/snippet}

<style>
	.sheet-aurora-layer {
		position: absolute;
		inset: -20%;
	}

	:global(.sheet-aurora-art) {
		filter: blur(68px) saturate(220%) contrast(1.12);
		opacity: 0.24;
		transform: scale(1.25);
	}

	:global(.dark) :global(.sheet-aurora-art) {
		opacity: 0.34;
	}

	@media (prefers-reduced-motion: no-preference) {
		:global(.sheet-aurora-art) {
			animation: sheet-aurora-drift 24s ease-in-out infinite alternate;
		}

		@keyframes sheet-aurora-drift {
			from {
				transform: scale(1.22) translate3d(-2%, -1.5%, 0) rotate(-1.5deg);
			}
			to {
				transform: scale(1.34) translate3d(2.5%, 2%, 0) rotate(1.5deg);
			}
		}
	}

	.sheet-aurora-veil {
		position: absolute;
		inset: 0;
		background: linear-gradient(
			165deg,
			color-mix(in srgb, var(--glass-strong) 42%, transparent) 0%,
			color-mix(in srgb, var(--glass-strong) 78%, transparent) 44%,
			color-mix(in srgb, var(--glass-strong) 94%, transparent) 100%
		);
	}

	.sheet-specular {
		position: absolute;
		inset: 0;
		background: radial-gradient(80% 42% at 50% 0%, var(--glass-highlight), transparent 70%);
		opacity: 0.32;
	}

	:global(.dark) .sheet-specular {
		opacity: 0.16;
	}

	:global([data-perf='low']) .sheet-ambient {
		display: none;
	}
</style>
