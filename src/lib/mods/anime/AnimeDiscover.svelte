<script lang="ts">
	/**
	 * 番剧 discovery grid: the Bangumi counterpart of the 豆瓣 browse grid.
	 *
	 * Bangumi is the catalogue, Kazumi-compatible rules are the playable half.
	 * A poster is a Bangumi subject; opening it hands the subject to
	 * `AnimeSourcesOverlay`, which searches every enabled rule by its Chinese
	 * title. Nothing here touches the rule engine until a poster is opened, so
	 * the tab shows real posters immediately — even before a rule is installed.
	 *
	 * The browse page owns the filter row, the compact sheet and the URL; this
	 * component is only the grid. It pages itself: the trending feed while no
	 * filter is set, the search endpoint once one is.
	 */
	import { untrack } from 'svelte';
	import { Copy, FilmSlate, MagnifyingGlass, Play } from 'phosphor-svelte';
	import {
		getTrending,
		searchSubjects,
		type BangumiSort,
		type BangumiSubject
	} from '#lib/api/bangumi';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import AnimeSourcesOverlay, { type AnimePlayed } from './AnimeSourcesOverlay.svelte';
	import type { MenuItem } from '#lib/ui/menu-types';
	import { toast } from 'svelte-sonner';

	let {
		sort = 'heat',
		tag = '',
		score = '',
		year = '',
		onReset,
		refreshToken = 0,
		onBusy
	}: {
		sort?: BangumiSort;
		tag?: string;
		score?: string;
		year?: string;
		onReset: () => void;
		/** Bumped by the page's 刷新 button; a change reloads the first page. */
		refreshToken?: number;
		/** Reports a manual refresh in flight, so the button can spin. */
		onBusy?: (busy: boolean) => void;
	} = $props();

	/* Rows per request, and how far below the view a page starts loading. */
	const PAGE_SIZE = 24;
	const PRELOAD_DISTANCE = 900;
	/* Two pages in a row with nothing usable ends the run instead of looping. */
	const DRY_PAGE_LIMIT = 2;

	let items = $state<BangumiSubject[]>([]);
	let loading = $state(true);
	let loadingMore = $state(false);
	let failed = $state(false);
	let moreFailed = $state(false);
	let hasMore = $state(true);
	let offset = 0;
	let loadToken = 0;
	/* The key of the query currently loaded (or being loaded). */
	let activeKey = '';
	/* Pages in a row that contributed nothing after filtering. */
	let dryPages = 0;
	/* A manual refresh is in flight: owned here so a superseded one cannot leave
	   the header button spinning. */
	let refreshRunning = false;

	let atEnd = $state(false);
	let sentinel = $state<HTMLDivElement | null>(null);
	let gridEl = $state<HTMLDivElement | null>(null);
	let columns = $state(3);

	let selected = $state<BangumiSubject | null>(null);
	let overlayOpen = $state(false);
	let lastPlayed = $state<AnimePlayed | null>(null);

	/*
	 * Trending is the default view because it needs no query: the tab has to
	 * show posters before anyone filters. Any real filter — including a sort
	 * other than 热度 — goes through the search endpoint, which understands them.
	 */
	const hasFilters = $derived(tag !== '' || score !== '' || year !== '');
	/* Chips say "a filter is applied" (the empty state's copy). */
	const filtered = $derived(hasFilters || sort !== 'heat');

	/* Fill the open cells of the current row, then one whole row. */
	const skeletonCount = $derived(((columns - (items.length % columns)) % columns) + columns);

	const empty = $derived(!loading && !failed && items.length === 0);

	function stateKey(): string {
		return [sort, tag, score, year].join('|');
	}

	async function load(reset: boolean, refresh = false) {
		const token = ++loadToken;
		if (reset) {
			/* A newer query cancels the refresh it interrupted. */
			if (refreshRunning) {
				refreshRunning = false;
				onBusy?.(false);
			}
			if (refresh) {
				refreshRunning = true;
				onBusy?.(true);
			}
			activeKey = stateKey();
			loading = true;
			failed = false;
			moreFailed = false;
			/* A refresh keeps the posters up until new ones land. */
			if (!refresh) items = [];
			offset = 0;
			hasMore = true;
			dryPages = 0;
		} else {
			loadingMore = true;
			moreFailed = false;
		}

		const start = reset ? 0 : offset;

		try {
			/*
			 * bgm.tv's search sorts by match/heat/rank/score — there is no date
			 * order. 首播 therefore asks for the hot page and orders it here, so the
			 * chip never turns into an HTTP 400 error screen.
			 */
			const requestSort: BangumiSort = sort === 'date' ? 'heat' : sort;
			/*
			 * The feed is the current lineup, so it is the honest universe for an
			 * unfiltered 热度 grid. 排名 and every filter use the search endpoint;
			 * 首播 then orders the page by air date below.
			 */
			const useTrending = !hasFilters && sort !== 'rank';
			const page = useTrending
				? await getTrending({ limit: PAGE_SIZE, offset: start }, { refresh })
				: await searchSubjects(
						{
							sort: requestSort,
							tag: tag || undefined,
							scoreMin: score ? Number(score) : undefined,
							year: year ? Number(year) : undefined,
							limit: PAGE_SIZE,
							offset: start
						},
						{ refresh }
					);

			if (token !== loadToken) return;

			/* Newest premiere first; entries without a date sink to the end. */
			const next =
				sort === 'date'
					? [...page].sort((left, right) => (right.airDate || '').localeCompare(left.airDate || ''))
					: page;

			offset = start + next.length;
			const usable = next.filter((item) => item.cover);
			const seen = new Set(items.map((item) => item.id));
			/* A refresh replaces the page outright; paging appends what is new. */
			const fresh = reset ? usable : usable.filter((item) => !seen.has(item.id));
			items = reset ? fresh : [...items, ...fresh];

			dryPages = fresh.length > 0 ? 0 : dryPages + 1;
			hasMore = next.length > 0 && dryPages < DRY_PAGE_LIMIT;
			if (refresh) toast.success('已刷新');
		} catch (error) {
			console.error('[AnimeDiscover] Failed to load Bangumi subjects:', error);
			if (token !== loadToken) return;
			if (refresh && items.length > 0) toast.error('番剧刷新失败，仍显示已有内容');
			else if (reset) failed = true;
			else moreFailed = true;
			hasMore = false;
		} finally {
			if (token === loadToken) {
				loading = false;
				loadingMore = false;
				if (refreshRunning) {
					refreshRunning = false;
					onBusy?.(false);
				}
			}
		}
	}

	/* The page's 刷新 button: reload the first page, cache read skipped in Rust. */
	let lastRefresh: number | undefined;
	$effect(() => {
		const asked = refreshToken;
		untrack(() => {
			if (lastRefresh === undefined) {
				lastRefresh = asked;
				return;
			}
			if (asked === lastRefresh) return;
			lastRefresh = asked;
			void load(true, true);
		});
	});

	/* A prop change is a filter change: load if the query is actually new. */
	let started = false;
	$effect(() => {
		const key = stateKey();
		untrack(() => {
			if (!started) {
				started = true;
				void load(true);
				return;
			}
			if (key !== activeKey) void load(true);
		});
	});

	/* The poster grid's column count, so the last row can be completed. */
	$effect(() => {
		const el = gridEl;
		if (!el) return;
		const measure = () => {
			const value = getComputedStyle(el).gridTemplateColumns;
			columns = Math.max(1, value.split(' ').filter(Boolean).length);
		};
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(el);
		return () => observer.disconnect();
	});

	/*
	 * Infinite scroll, rooted at the shell's `<main>`: it is the scroll
	 * container, and rooting at the viewport lets its clip eat the preload
	 * margin so the sentinel only fires on its last visible pixel.
	 */
	$effect(() => {
		const el = sentinel;
		atEnd = false;
		if (!el) return;
		const root = el.closest('main');
		const observer = new IntersectionObserver(
			(entries) => {
				atEnd = Boolean(entries[0]?.isIntersecting);
			},
			{ root, rootMargin: `${PRELOAD_DISTANCE}px 0px` }
		);
		observer.observe(el);
		return () => observer.disconnect();
	});

	/* Pulls again whenever a page lands while the sentinel is still in range. */
	$effect(() => {
		if (!atEnd || loading || loadingMore || failed || moreFailed || !hasMore) return;
		void load(false);
	});

	function openSubject(subject: BangumiSubject) {
		selected = subject;
		overlayOpen = true;
	}

	function ratingOf(subject: BangumiSubject): string {
		return subject.score > 0 ? subject.score.toFixed(1) : '';
	}

	function yearOf(subject: BangumiSubject): string {
		return subject.airDate.slice(0, 4);
	}

	function genreOf(subject: BangumiSubject): string {
		return subject.platform || subject.tags[0] || '番剧';
	}

	function subOf(subject: BangumiSubject): string {
		return subject.eps > 0 ? `${subject.eps} 集` : '';
	}

	function menuFor(subject: BangumiSubject): MenuItem[] {
		return [
			{ id: 'sources', label: '查找片源', icon: Play, onSelect: () => openSubject(subject) },
			{
				id: 'copy',
				label: '复制片名',
				icon: Copy,
				separatorBefore: true,
				onSelect: () => {
					navigator.clipboard
						.writeText(subject.title)
						.then(() => toast.success('已复制片名'))
						.catch(() => toast.error('无法访问剪贴板'));
				}
			}
		];
	}
</script>

{#if failed && items.length === 0}
	<EmptyState
		icon={FilmSlate}
		title="取不到番剧列表"
		description="Bangumi 没有回答。检查网络连接后重试，当前的筛选条件会保留。"
	>
		{#snippet action()}
			<button
				type="button"
				onclick={() => void load(true)}
				class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
			>
				重新载入
			</button>
		{/snippet}
	</EmptyState>
{:else if empty}
	{#if filtered}
		<EmptyState
			icon={MagnifyingGlass}
			title="没有匹配的番剧"
			description="换个标签、年份或评分再看看，也可以清除筛选回到本周热门。"
		>
			{#snippet action()}
				<button
					type="button"
					onclick={onReset}
					class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
				>
					清除筛选
				</button>
			{/snippet}
		</EmptyState>
	{:else}
		<EmptyState
			icon={FilmSlate}
			title="Bangumi 暂时没有番剧"
			description="本周热门是空的，可能是 Bangumi 服务暂时不可用。稍后重试。"
		>
			{#snippet action()}
				<button
					type="button"
					onclick={() => void load(true)}
					class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
				>
					重试
				</button>
			{/snippet}
		</EmptyState>
	{/if}
{:else}
	<!-- Three across a phone, then one more per breakpoint: the 豆瓣 grid's rhythm. -->
	<div
		bind:this={gridEl}
		class="grid grid-cols-3 gap-x-3 gap-y-5 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7"
		aria-busy={loading || loadingMore}
	>
		{#if loading && items.length === 0}
			{#each Array.from({ length: columns * 2 }, (_, i) => `s${i}`) as key (key)}
				<div>
					<div class="skeleton aspect-2/3 w-full rounded-tile"></div>
					<div class="skeleton mt-2 h-3 w-3/4 rounded-full"></div>
					<div class="skeleton mt-1.5 h-2.5 w-1/2 rounded-full"></div>
				</div>
			{/each}
		{:else}
			{#each items as subject (subject.id)}
				<PosterCard
					title={subject.title}
					art={subject.cover}
					rating={ratingOf(subject)}
					year={yearOf(subject)}
					genre={genreOf(subject)}
					sub={subOf(subject)}
					contextItems={menuFor(subject)}
					onclick={() => openSubject(subject)}
				/>
			{/each}
			{#if loadingMore}
				{#each Array.from({ length: skeletonCount }, (_, i) => `m${i}`) as key (key)}
					<div>
						<div class="skeleton aspect-2/3 w-full rounded-tile"></div>
						<div class="skeleton mt-2 h-3 w-3/4 rounded-full"></div>
						<div class="skeleton mt-1.5 h-2.5 w-1/2 rounded-full"></div>
					</div>
				{/each}
			{/if}
		{/if}
	</div>

	<div bind:this={sentinel} class="h-px w-full" aria-hidden="true"></div>

	{#if moreFailed}
		<div class="flex flex-wrap items-center justify-center gap-3 py-6">
			<p class="text-footnote text-label-3">更多番剧没有载入，网络可能中断了。</p>
			<button
				type="button"
				onclick={() => void load(false)}
				class="press h-8 rounded-full border border-sep bg-fill/60 px-3.5 text-[11.5px] font-medium text-label transition-colors hover:bg-fill-2"
			>
				重试
			</button>
		</div>
	{:else if !loading && !loadingMore && !hasMore && items.length > 0}
		<p class="py-6 text-center text-footnote text-label-3">已经到底了</p>
	{/if}
{/if}

<AnimeSourcesOverlay bind:open={overlayOpen} subject={selected} bind:played={lastPlayed} />
