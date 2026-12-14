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
	import { FilmSlate, MagnifyingGlass } from 'phosphor-svelte';
	import {
		getTrending,
		searchSubjects,
		type BangumiSort,
		type BangumiSubject
	} from '#lib/api/bangumi';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import PosterGrid from '#lib/components/PosterGrid.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import AnimeSourcesOverlay, { type AnimePlayed } from './AnimeSourcesOverlay.svelte';
	import { buildSubjectMenu } from '#lib/utils/subject-menu';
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

	const PAGE_SIZE = 24;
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

	let selected = $state<BangumiSubject | null>(null);
	let overlayOpen = $state(false);
	let lastPlayed = $state<AnimePlayed | null>(null);

	const hasFilters = $derived(tag !== '' || score !== '' || year !== '');
	const filtered = $derived(hasFilters || sort !== 'heat');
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
					? page.toSorted((left, right) => (right.airDate || '').localeCompare(left.airDate || ''))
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

	function openSubject(subject: BangumiSubject) {
		selected = subject;
		overlayOpen = true;
	}

	function menuFor(subject: BangumiSubject) {
		return buildSubjectMenu({
			id: String(subject.id),
			source: 'bangumi',
			title: subject.title,
			cover: subject.cover,
			onOpen: () => openSubject(subject)
		});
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
	<PosterGrid
		{items}
		{loading}
		{loadingMore}
		{hasMore}
		{moreFailed}
		moreErrorText="更多番剧没有载入，网络可能中断了。"
		onLoadMore={() => void load(false)}
	>
		{#snippet card(subject)}
			<PosterCard
				title={subject.title}
				art={subject.cover}
				rating={subject.score > 0 ? subject.score.toFixed(1) : ''}
				year={subject.airDate.slice(0, 4)}
				genre={subject.platform || subject.tags[0] || '番剧'}
				sub={subject.eps > 0 ? `${subject.eps} 集` : ''}
				contextItems={menuFor(subject)}
				onclick={() => openSubject(subject)}
			/>
		{/snippet}
	</PosterGrid>
{/if}

<AnimeSourcesOverlay bind:open={overlayOpen} subject={selected} bind:played={lastPlayed} />
