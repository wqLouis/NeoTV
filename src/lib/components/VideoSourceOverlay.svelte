<script lang="ts">
	import { goto, beforeNavigate } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { search } from '#lib/api/search';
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
	import type { RawGroup, SearchGroup } from '#lib/utils/ranking';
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
	import EpisodeDownloadPicker from '#lib/components/EpisodeDownloadPicker.svelte';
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
	let responded = $state(0);
	let requested = $state(0);
	let groupedResults = $state<SearchGroup[]>([]);
	const speedCache = new SvelteMap<string, SpeedTestResult>();
	let selectedDescription = $state('');
	/* Douban's abstract endpoint fills the metadata the list APIs omit. */
	let abstract = $state<DoubanAbstract | null>(null);
	/* The phone's one disclosure over 导演/主演/简介/短评. */
	let copyOpen = $state(false);
	/* The fuzzy tail of a title search starts folded. */
	let foldOpen = $state(false);

	/* Kept so measured speeds can re-rank the list without searching again. */
	let rawGroups: RawGroup[] = [];
	let lastQuery = '';
	let lastIsMovie = false;
	let lastTags: string[] = [];
	let sourceFade = $state({ start: false, end: false });
	let detailFade = $state({ start: false, end: false });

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
	/* Nothing to disclose: the sheet then ends on the list. */
	const hasCopy = $derived(
		directors.length > 0 ||
			cast.length > 0 ||
			Boolean(selectedDescription) ||
			Boolean(abstract?.quote)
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
			copyOpen = false;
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
				copyOpen = false;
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
	/* One line of matches in a 44rem pane reads as a broken sheet, so a short
	   answer gets a short sheet. Both heights are fixed: the panel never animates
	   its height, which is what used to replay a stale value and flicker. */
	const sheetRows = $derived(primaryGroups.length + (foldExpanded ? otherGroups.length : 0));
	const sheetHeight = $derived(
		sheetRows <= 6
			? 'h-[min(30rem,calc(var(--app-h)-3rem))]'
			: 'h-[min(50rem,calc(var(--app-h)-1.5rem))]'
	);

	/* Emphasis is earned: only a list actually ranked by measured speeds may
	   tint its first row or call it 最快. */
	const speedRanked = $derived(
		groupedResults.length > 0 &&
			groupedResults.every((group) => speedCache.has(group.sources[0].result.source_code))
	);
	const sourceCount = $derived(
		new Set(groupedResults.flatMap((group) => group.sources.map((s) => s.result.source_code))).size
	);
	const listState = $derived.by(() => {
		if (loading || groupedResults.length === 0) return '';
		const count = `${groupedResults.length} 个结果`;
		if (measuring) return `${count} · 正在测速…`;
		return speedCache.size > 0 ? `${count} · 按速度排序` : count;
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
		requested = settingsStore.selectedApis.length + settingsStore.customApis.length;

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

	/* One line at a time: the detail request is visible work, and two presses
	   on the same row would resolve the same playlist twice. */
	let downloadCode = $state<string | null>(null);
	/* Offline copies are a native-only affordance; the browser preview has no
	   filesystem to write to. */
	const canDownload = isTauri();

	/* The picker, once a line has answered with more than one episode. */
	let pickerOpen = $state(false);
	let pickerEpisodes = $state<{ label: string; existing?: boolean }[]>([]);
	let pickerTitle = $state('');
	let pickerSummary = $state('');
	let pickerGroup = $state<SearchGroup | null>(null);
	let pickerLine = $state<Episode[]>([]);

	/**
	 * Offline copy of the line under the pointer. A film has one episode and
	 * starts at once; a series opens the picker, because the episodes are what
	 * the viewer actually chooses between.
	 */
	async function downloadGroup(group: SearchGroup) {
		const best = group.sources[0];
		if (!best || downloadCode) return;
		downloadCode = best.result.source_code;
		try {
			const episodes = await resolveEpisodes(best.result);
			if (episodes.length === 0) {
				toast.error('这条线路没有可以直接下载的播放列表');
				return;
			}
			if (episodes.length === 1) {
				await queueLine(group, episodes, [0]);
				return;
			}
			await downloadsStore.ensureLoaded();
			pickerGroup = group;
			pickerLine = episodes;
			pickerTitle = group.name;
			pickerSummary = `${best.result.source_name} · 共 ${episodes.length} 集`;
			pickerEpisodes = episodes.map((episode) => ({
				label: episode.episode,
				existing: Boolean(
					downloadsStore.find({
						title: group.name,
						source: best.result.source_code,
						episode: episode.episode
					})
				)
			}));
			pickerOpen = true;
		} catch (cause) {
			console.error('[Sources] download failed:', cause);
			toast.error('无法下载这条线路', { description: downloadErrorMessage(cause) });
		} finally {
			downloadCode = null;
		}
	}

	async function queueLine(group: SearchGroup, episodes: Episode[], indices: number[]) {
		const best = group.sources[0];
		if (!best) return;
		const result = await downloadEpisodes({
			title: group.name,
			cover: group.cover || best.result.vod_pic,
			source: best.result,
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

	function handlePlay(group: SearchGroup) {
		const bestSource = group.sources[0];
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
			toast.success('已添加到收藏');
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
		return ms < 1000 ? `${Math.round(ms)} 毫秒` : `${(ms / 1000).toFixed(1)} 秒`;
	}
</script>

<dialog
	bind:this={dialogEl}
	data-sheet
	closedby="any"
	aria-label={item ? `${item.title} 播放源` : '播放源'}
	onclose={handleClose}
	class="m-auto max-h-[min(50rem,calc(var(--app-h)-1.5rem))] w-[calc(100%-1.5rem)] max-w-[min(56rem,calc(var(--app-w)-3rem))] max-lg:m-0 max-lg:h-[var(--app-h)] max-lg:max-h-none max-lg:w-[var(--app-w)] max-lg:max-w-none"
>
	{#if item}
		<div
			class="flex {sheetHeight} flex-col overflow-hidden rounded-[18px] border border-sep/80 bg-elev text-label shadow-float focus-visible:outline-none max-lg:h-full max-lg:max-h-none max-lg:rounded-none max-lg:border-0"
			style:view-transition-name={navigatingToPlayer ? '' : MORPH.surface}
			data-panel
			tabindex="-1"
		>
			<header
				class="flex items-center gap-3 border-b border-sep/60 px-5 py-3 max-lg:pt-[max(0.75rem,var(--safe-top))]"
			>
				<div class="min-w-0 flex-1">
					<p class="truncate text-caption text-label-2">
						{loading ? '搜索中…' : `${groupedResults.length} 条结果 · ${sourceCount} 个片源`}
					</p>
				</div>
				<button
					type="button"
					aria-pressed={isFavorited}
					aria-label={isFavorited ? '取消收藏' : '添加到收藏'}
					onclick={handleToggleFavorite}
					class="tap press grid size-7 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:text-label max-lg:size-9 max-md:hidden"
				>
					<Heart class="size-4 {isFavorited ? 'fill-accent text-accent' : ''}" aria-hidden="true" />
				</button>
				<button
					type="button"
					aria-label="关闭"
					onclick={() => dialogEl && hideDialog(dialogEl)}
					class="tap press grid size-7 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:text-label max-lg:size-9 max-md:size-11"
				>
					<X class="size-4" aria-hidden="true" />
				</button>
			</header>

			<div
				class="scrollbar-hide flex min-h-0 flex-1 flex-col max-md:block max-md:overflow-y-auto max-md:overscroll-contain md:flex-row"
			>
				<!--
					Phone: the title page compressed to one block, so the 线路 list sits in
					the first viewport instead of two screens down. The heart moves here
					from the toolbar, where it stays on tablet and desktop.
				-->
				<div class="flex items-start gap-3 border-b border-sep/60 px-5 pt-4 pb-3 md:hidden">
					<div class="aspect-2/3 w-14 shrink-0 overflow-hidden rounded-[6px] bg-fill-2">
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
								<FilmSlate class="size-4" aria-hidden="true" />
							</div>
						{/if}
					</div>
					<div class="min-w-0 flex-1 pt-0.5">
						<h2 class="text-title-2 text-balance text-label">{item.title}</h2>
						{#if score}
							<p class="mt-1 text-caption text-label-2">
								豆瓣 <span class="tnum font-semibold text-label">{score}</span>
							</p>
						{/if}
						{#if meta}
							<p class="mt-1 text-caption leading-snug text-label-3">{meta}</p>
						{/if}
					</div>
					<button
						type="button"
						aria-pressed={isFavorited}
						aria-label={isFavorited ? '取消收藏' : '添加到收藏'}
						onclick={handleToggleFavorite}
						class="tap press grid size-11 shrink-0 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:text-label"
					>
						<Heart
							class="size-4 {isFavorited ? 'fill-accent text-accent' : ''}"
							aria-hidden="true"
						/>
					</button>
				</div>

				<!-- Detail column: the poster is the card, the copy sits on its fade. -->
				<div
					class="relative min-w-0 shrink-0 border-sep/60 max-md:hidden md:w-[17rem] md:border-r lg:w-[19rem]"
				>
					<div
						class="custom-scroll h-full min-h-0 overflow-y-auto overscroll-contain max-md:h-auto max-md:overflow-visible"
						use:scrollEdge={{ onchange: (state) => (detailFade = state) }}
					>
						<div class="relative">
							<div
								class="aspect-2/3 max-h-[62vh] w-full overflow-hidden bg-fill-2 md:max-h-none"
								style:view-transition-name={navigatingToPlayer ? '' : MORPH.poster}
							>
								<CachedImage
									src={item.cover_url || item.cover}
									alt={item.title}
									class="size-full object-cover"
									referer="https://movie.douban.com/"
									lazy={false}
								/>
							</div>
							<span class="poster-scrim" aria-hidden="true"></span>
							<span class="poster-blur" aria-hidden="true"></span>

							<div class="absolute inset-x-0 bottom-0 z-1 px-5 pb-4">
								{#if score}
									<p class="text-caption font-semibold text-white/80">
										豆瓣 <span class="tnum text-white">{score}</span>
									</p>
								{/if}
								<h2
									class="mt-1 text-[1.5rem] leading-[1.1] font-bold tracking-[-0.02em] text-balance text-white"
								>
									{item.title}
								</h2>
								{#if meta}
									<p class="mt-1.5 text-caption leading-snug text-white/75">{meta}</p>
								{/if}
							</div>
						</div>

						<div class="px-5 py-5">
							{@render longformCopy()}
						</div>
					</div>

					<!-- Same scroll edge as the line list: the copy dissolves instead of cutting. -->
					<div
						class="edge-fade edge-fade-t top-0"
						style="--edge-color: var(--bg-elev)"
						data-visible={detailFade.start}
						aria-hidden="true"
					></div>
					<div
						class="edge-fade edge-fade-b bottom-0"
						style="--edge-color: var(--bg-elev)"
						data-visible={detailFade.end}
						aria-hidden="true"
					></div>
				</div>

				<!-- Source column -->
				<div class="relative flex min-h-0 min-w-0 flex-1 flex-col max-md:block max-md:flex-none">
					<div class="flex items-center justify-between px-5 pt-4 pb-2">
						<h3 class="text-footnote font-semibold text-label-2">线路</h3>
						<span class="text-caption text-label-3">{listState}</span>
					</div>

					<!-- The scroll fade belongs to this viewport, not the scrolling content,
					     so it never lands over the 线路 heading or travels with the list. -->
					<div class="relative min-h-0 min-w-0 flex-1 max-md:min-h-0">
						<div
							class="custom-scroll scrollbar-hide h-full min-h-0 overflow-y-auto overscroll-contain px-3 pb-2 max-md:h-auto max-md:overflow-visible md:pb-[max(1rem,var(--safe-bottom))]"
							use:scrollEdge={{ onchange: (state) => (sourceFade = state) }}
						>
							{#if loading}
								<ul class="space-y-1.5" aria-busy="true">
									{#each ['a', 'b', 'c', 'd'] as key (key)}
										<li class="flex items-center gap-3 rounded-tile p-2.5">
											<div class="skeleton aspect-2/3 w-10 rounded-[6px]"></div>
											<div class="flex-1 space-y-2">
												<div class="skeleton h-3 w-1/2 rounded-full"></div>
												<div class="skeleton h-3 w-1/3 rounded-full"></div>
											</div>
											<div class="skeleton h-8 w-16 rounded-full"></div>
										</li>
									{/each}
								</ul>
							{:else if groupedResults.length === 0}
								<div class="flex flex-col items-center justify-center px-6 py-16 text-center">
									<div
										class="mb-3 grid size-12 place-items-center rounded-full bg-fill-2 text-label-2"
									>
										{#if failed}
											<WarningCircle class="size-5" aria-hidden="true" />
										{:else}
											<FilmSlate class="size-5" aria-hidden="true" />
										{/if}
									</div>
									<p class="text-subhead font-medium text-label">
										{failed ? '片源查询失败' : '没有找到线路'}
									</p>
									<p class="mt-1 max-w-xs text-caption text-label-2">
										{failed
											? '网络请求没有完成。检查连接后重试，片源服务偶尔会超时。'
											: responded < requested
												? `只有 ${responded}/${requested} 个片源响应，其余的没有返回数据。可以再试一次。`
												: '这个条目暂时没有可播放的线路，试试在搜索页手动搜索。'}
									</p>
									{#if failed && item}
										<button
											type="button"
											onclick={() => searchSources(item!.title)}
											class="press mt-4 inline-flex h-8 items-center rounded-[8px] bg-fill px-3 text-[12px] font-medium text-label hover:bg-fill-2"
										>
											重试
										</button>
									{/if}
								</div>
							{:else}
								<ul class="space-y-1.5">
									{#each primaryGroups as group, index (group.id)}
										{@render sourceRow(group, index === 0 && speedRanked)}
									{/each}

									<!-- The fuzzy tail: real results, but never mixed into the film's own rows. -->
									{#if otherGroups.length > 0}
										<li class="pt-1">
											<button
												type="button"
												aria-expanded={foldExpanded}
												onclick={() => (foldOpen = !foldOpen)}
												class="press flex w-full items-center gap-2 rounded-tile px-2.5 py-2 text-left text-footnote text-label-2 transition-colors hover:bg-fill/60 hover:text-label max-md:min-h-11"
											>
												<span class="font-medium">其他相似结果</span>
												<span class="tnum text-label-3">{otherGroups.length}</span>
												<CaretDown
													size={10}
													weight="bold"
													class="ml-auto shrink-0 text-label-3 transition-[rotate] duration-(--dur-2) ease-(--ease-standard) {foldExpanded
														? 'rotate-180'
														: ''}"
													aria-hidden="true"
												/>
											</button>
											{#if foldExpanded}
												<ul class="mt-1.5 space-y-1.5" transition:slide={disclosure()}>
													{#each otherGroups as group (group.id)}
														{@render sourceRow(group, false)}
													{/each}
												</ul>
											{/if}
										</li>
									{/if}
								</ul>
							{/if}
						</div>

						<div
							class="edge-fade edge-fade-t top-0 max-md:hidden"
							style="--edge-color: var(--bg-elev)"
							data-visible={!loading && sourceFade.start}
							aria-hidden="true"
						></div>
						<div
							class="edge-fade edge-fade-b bottom-0 max-md:hidden"
							style="--edge-color: var(--bg-elev)"
							data-visible={!loading && sourceFade.end}
							aria-hidden="true"
						></div>
					</div>
				</div>

				<!-- Phone: the long-form copy follows the list, closed by default. -->
				<div class="px-2 pb-[max(1rem,var(--safe-bottom))] md:hidden">
					{#if hasCopy}
						<div class="mt-1 border-t border-sep/60 pt-1">
							<button
								type="button"
								aria-expanded={copyOpen}
								onclick={() => (copyOpen = !copyOpen)}
								class="press flex min-h-11 w-full items-center gap-2 rounded-tile px-3 text-left text-footnote font-medium text-label-2 transition-colors hover:bg-fill/60 hover:text-label"
							>
								<span>{copyOpen ? '收起简介' : '展开简介'}</span>
								<CaretDown
									size={10}
									weight="bold"
									class="ml-auto shrink-0 text-label-3 transition-[rotate] duration-(--dur-2) ease-(--ease-standard) {copyOpen
										? 'rotate-180'
										: ''}"
									aria-hidden="true"
								/>
							</button>
							{#if copyOpen}
								<div class="px-3 pt-2 pb-3" transition:slide={disclosure()}>
									{@render longformCopy()}
								</div>
							{/if}
						</div>
					{/if}
				</div>
			</div>
		</div>
	{/if}
</dialog>

<EpisodeDownloadPicker
	bind:open={pickerOpen}
	title={pickerTitle}
	summary={pickerSummary}
	episodes={pickerEpisodes}
	onconfirm={async (indices) => {
		if (pickerGroup) await queueLine(pickerGroup, pickerLine, indices);
	}}
/>

<!--
	The long-form copy, shared by the desktop pane and the phone disclosure, so the
	two layouts cannot drift.
-->
{#snippet longformCopy()}
	{#if directors.length > 0}
		<p class="line-clamp-2 text-caption text-label-2">导演 {directors.join(' / ')}</p>
	{/if}
	{#if cast.length > 0}
		<p class="mt-1 line-clamp-2 text-caption text-label-2">主演 {cast.slice(0, 3).join(' / ')}</p>
	{/if}

	{#if selectedDescription}
		<section class="mt-4">
			<h3 class="mb-1.5 text-caption font-medium text-label-3">简介</h3>
			<ExpandableText text={selectedDescription} />
		</section>
	{/if}

	{#if abstract?.quote}
		<section class="mt-4">
			<h3 class="mb-1.5 text-caption font-medium text-label-3">豆瓣短评</h3>
			<blockquote class="rounded-tile bg-fill/60 p-3 text-caption leading-relaxed text-label-2">
				{abstract.quote.content}
				{#if abstract.quote.author}
					<footer class="mt-1 text-caption-2 text-label-3">— {abstract.quote.author}</footer>
				{/if}
			</blockquote>
		</section>
	{/if}
{/snippet}

<!-- One row, shared by the film's own results and the folded tail, so they cannot drift. -->
{#snippet sourceRow(group: SearchGroup, emphasized: boolean)}
	{@const best = group.sources[0]}
	{@const level = signalStrength(best.speedMs)}
	<li>
		<div
			class="group relative rounded-tile transition-colors hover:bg-fill/60 {emphasized
				? 'bg-fill/70'
				: ''}"
		>
			<div class="flex items-center">
				<button
					type="button"
					onclick={() => handlePlay(group)}
					class="flex min-w-0 flex-1 items-center gap-3 p-2.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent"
					aria-label={`用 ${best.result.source_name} 播放 ${group.name}`}
				>
					<div class="aspect-2/3 w-10 shrink-0 overflow-hidden rounded-[6px] bg-fill-2">
						{#if group.cover || best.result.vod_pic}
							<CachedImage
								src={group.cover || best.result.vod_pic}
								alt=""
								class="size-full object-cover"
								referer="https://movie.douban.com/"
							/>
						{:else}
							<div class="grid size-full place-items-center text-label-4">
								<FilmSlate class="size-4" aria-hidden="true" />
							</div>
						{/if}
					</div>

					<div class="min-w-0 flex-1">
						<p class="truncate text-subhead font-medium text-label">
							{group.name}
						</p>
						<div class="mt-0.5 flex min-w-0 items-center gap-2 text-[10px] text-label-3">
							{#if group.year}
								<span class="tnum shrink-0">{group.year}</span>
							{/if}
							{#if emphasized}
								<span
									class="shrink-0 rounded-[3px] bg-accent-soft px-1 text-[10px] font-semibold text-accent-text"
								>
									最快
								</span>
							{/if}
							<span class="truncate">{best.result.source_name}</span>
							<span class="shrink-0" aria-hidden="true">·</span>
							<span class="tnum shrink-0 whitespace-nowrap">
								{group.sources.length} 条线路
							</span>
						</div>
					</div>
				</button>

				<!--
				The transport lives outside the row's link-like button: a download is a
				second action on the same line, not a nested button, and on touch both
				need their own 44px target.
			-->
				<div class="flex shrink-0 items-center gap-2 pr-2.5 sm:gap-3">
					<div class="hidden items-end gap-[2px] sm:flex" aria-hidden="true">
						{#each [1, 2, 3, 4] as bar (bar)}
							<span
								class="w-[3px] rounded-full {bar <= level
									? signalTone(level, best.speedMs)
									: 'bg-label-4'} {bar === 1
									? 'h-1'
									: bar === 2
										? 'h-2'
										: bar === 3
											? 'h-3'
											: 'h-4'}"
							></span>
						{/each}
					</div>
					<!-- Width stays reserved so unmeasured rows do not jitter the column. -->
					<span class="tnum hidden w-14 text-right text-caption text-label-2 sm:block">
						{formatSpeed(best.speedMs)}
					</span>
					{#if canDownload}
						<button
							type="button"
							onclick={() => void downloadGroup(group)}
							disabled={downloadCode !== null}
							aria-label={`下载 ${group.name} · ${best.result.source_name}`}
							title="下载这条线路"
							class="press tap grid size-8 place-items-center rounded-full text-label-3 transition-colors hover:bg-fill-2 hover:text-label disabled:opacity-40 max-md:size-11"
						>
							{#if downloadCode === best.result.source_code}
								<span
									class="size-3.5 animate-spin rounded-full border-[1.5px] border-label-4 border-t-label-2"
									aria-hidden="true"
								></span>
							{:else}
								<DownloadSimple class="size-4" aria-hidden="true" />
							{/if}
						</button>
					{/if}
					<button
						type="button"
						onclick={() => handlePlay(group)}
						class="press grid size-8 place-items-center rounded-full bg-label text-bg transition-opacity max-md:size-11"
						aria-hidden="true"
						tabindex="-1"
					>
						<Play class="size-3.5 fill-current" aria-hidden="true" />
					</button>
				</div>
			</div>

			{#if group.sources.length > 1}
				<div class="flex flex-wrap gap-1 px-3 pb-2.5 pl-[4.4rem]">
					{#each group.sources.slice(1) as scored (scored.result.source_code + '-' + scored.result.vod_id)}
						<button
							type="button"
							onclick={() => handlePlay(group)}
							class="press inline-flex max-w-full items-center gap-1.5 rounded-full bg-fill px-2.5 py-1 text-caption-2 text-label-2 transition-colors hover:text-label"
							aria-label={`备用线路 ${scored.result.source_name}`}
						>
							<span
								class="size-1.5 shrink-0 rounded-full {signalTone(
									signalStrength(scored.speedMs),
									scored.speedMs
								)}"
								aria-hidden="true"
							></span>
							<span class="truncate">{scored.result.source_name}</span>
							{#if scored.speedMs !== undefined}
								<span class="tnum shrink-0 text-label-3">
									{formatSpeed(scored.speedMs)}
								</span>
							{/if}
						</button>
					{/each}
				</div>
			{/if}
		</div>
	</li>
{/snippet}
