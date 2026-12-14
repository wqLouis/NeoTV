<script lang="ts">
	import { onMount } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { FilmSlate, DownloadSimple, SquaresFour, ArrowClockwise } from 'phosphor-svelte';
	import { searchSubjects, type DoubanSubject } from '#lib/api/douban';
	import { favouritesStore } from '#lib/stores/favourites.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import Shelf from '#lib/ui/Shelf.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import HeroBillboard, { type BillboardItem } from '#lib/components/HeroBillboard.svelte';
	import HomeSkeleton from '#lib/components/HomeSkeleton.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import {
		getCalendar,
		getTrending,
		searchSubjects as searchBangumi,
		type BangumiSubject
	} from '#lib/api/bangumi';
	import AnimeSourcesOverlay, {
		type AnimePlayed
	} from '#lib/mods/anime/AnimeSourcesOverlay.svelte';
	import { animeRulesStore } from '#lib/mods/anime/rules.svelte';
	import type { MenuItem } from '#lib/ui/menu-types';
	import { downloadSubjectFromMenu } from '#lib/utils/download-actions';
	import { buildSubjectMenu, toggleSubjectFavourite } from '#lib/utils/subject-menu';
	import { toast } from 'svelte-sonner';

	type Kind = 'movie' | 'tv' | 'anime';
	type Chart = Exclude<Kind, 'anime'>;

	const todayWeekday = new Date().getDay() || 7;

	let kind = $state<Kind>('movie');
	let hot = $state<DoubanSubject[]>([]);
	let latest = $state<DoubanSubject[]>([]);
	let top = $state<DoubanSubject[]>([]);
	let loading = $state(true);
	let failed = $state(false);
	let refreshing = $state(false);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);

	let animeSelected = $state<BangumiSubject | null>(null);
	let animeOverlayOpen = $state(false);
	let animePlayed = $state<AnimePlayed | null>(null);
	let animeHot = $state<BangumiSubject[]>([]);
	let animeCalendar = $state<{ weekday: number; label: string; items: BangumiSubject[] }[]>([]);
	let animeTop = $state<BangumiSubject[]>([]);
	let animeLoading = $state(false);
	let animeFailed = $state(false);
	let animeLoaded = false;
	let animeLoadToken = 0;
	let animeFeaturedId = $state<number | null>(null);
	let featuredId = $state<string | null>(null);

	const typeOptions = [
		{ value: 'movie' as Kind, label: '电影' },
		{ value: 'tv' as Kind, label: '剧集' },
		{ value: 'anime' as Kind, label: '番剧' }
	];

	const kindLabel = $derived(kind === 'movie' ? '电影' : kind === 'tv' ? '剧集' : '番剧');

	const featured = $derived(
		hot.find((s) => s.id === featuredId) ??
			latest.find((s) => s.id === featuredId) ??
			hot[0] ??
			latest[0] ??
			null
	);
	const featuredRow = $derived(featured && hot.some((s) => s.id === featured.id) ? hot : latest);
	const upNext = $derived(featuredRow.filter((s) => s.id !== featured?.id).slice(0, 3));
	const billboardIds = $derived(
		new Set([featured?.id, ...upNext.map((s) => s.id)].filter(Boolean) as string[])
	);

	const doubanBillboard = $derived.by<BillboardItem | null>(() => {
		if (!featured) return null;
		const credits = [
			featured.director?.length ? `导演 ${featured.director.slice(0, 2).join(' / ')}` : '',
			featured.actors?.length ? `主演 ${featured.actors.slice(0, 3).join(' / ')}` : ''
		]
			.filter(Boolean)
			.join(' · ');
		return {
			id: featured.id,
			title: featured.title,
			cover: featured.cover,
			referer: 'https://movie.douban.com/',
			scoreLabel: featured.rate ? `豆瓣 ${featured.rate}` : undefined,
			meta: kindLabel,
			credits
		};
	});

	const animeFeatured = $derived(
		animeHot.find((s) => s.id === animeFeaturedId) ?? animeHot[0] ?? null
	);
	const animeUpNext = $derived(animeHot.filter((s) => s.id !== animeFeatured?.id).slice(0, 3));
	const animeBillboardIds = $derived(
		new Set([animeFeatured?.id, ...animeUpNext.map((s) => s.id)].filter(Boolean) as number[])
	);
	const animeTodayRow = $derived(animeCalendar.find((row) => row.weekday === todayWeekday) ?? null);

	const animeBillboard = $derived.by<BillboardItem | null>(() => {
		const subject = animeFeatured;
		if (!subject) return null;
		const infoParts = (subject.info || '')
			.split('/')
			.map((part) => part.replace(/[（(][^）)]*[）)]/g, '').trim())
			.filter(
				(part) =>
					part &&
					!/^\d{1,4}\s*[话集]/.test(part) &&
					!/^\d{4}年/.test(part) &&
					part !== subject.platform
			);
		return {
			id: String(subject.id),
			title: subject.title,
			cover: subject.cover,
			scoreLabel: subject.score > 0 ? `Bangumi ${subject.score.toFixed(1)}` : undefined,
			meta: ['番剧', subject.eps > 0 ? `${subject.eps} 集` : ''].filter(Boolean).join(' · '),
			credits: subject.tags.slice(0, 4).join(' · '),
			infoLine: [subject.airDate ? `首播 ${subject.airDate}` : '', ...infoParts.slice(0, 3)]
				.filter(Boolean)
				.join(' · ')
		};
	});

	function openSubject(subject: DoubanSubject) {
		selected = subject;
		overlayOpen = true;
	}

	function openAnime(subject: BangumiSubject) {
		animeSelected = subject;
		animeOverlayOpen = true;
	}

	function menuFor(subject: DoubanSubject): MenuItem[] {
		const base = buildSubjectMenu({
			id: subject.id,
			source: 'douban',
			title: subject.title,
			cover: subject.cover_url || subject.cover,
			onOpen: () => openSubject(subject)
		});
		base.splice(1, 0, {
			id: 'download',
			label: '下载',
			icon: DownloadSimple,
			onSelect: () => void downloadSubjectFromMenu(subject)
		});
		return base;
	}

	function animeMenu(subject: BangumiSubject): MenuItem[] {
		return buildSubjectMenu({
			id: String(subject.id),
			source: 'bangumi',
			title: subject.title,
			cover: subject.cover,
			onOpen: () => openAnime(subject)
		});
	}

	let requestToken = 0;
	interface KindRows {
		hot: DoubanSubject[];
		latest: DoubanSubject[];
		top: DoubanSubject[];
	}
	const rowsByKind = new SvelteMap<Kind, KindRows>();
	const pendingByKind = new SvelteMap<Kind, Promise<KindRows>>();

	const hotShelfTitle = $derived(kind === 'movie' ? '热门电影' : '热门剧集');
	const latestShelfTitle = $derived(kind === 'movie' ? '最新上架' : '最新剧集');
	const topShelfTitle = $derived(kind === 'movie' ? '豆瓣高分' : '高分剧集');
	const browseHref = $derived(kind === 'movie' ? resolve('/browse') : resolve('/browse?type=tv'));

	function isEmpty(rows: KindRows): boolean {
		return rows.hot.length === 0 && rows.latest.length === 0 && rows.top.length === 0;
	}

	function applyRows(rows: KindRows) {
		hot = rows.hot;
		latest = rows.latest;
		top = rows.top;
	}

	async function fetchKind(next: Chart, force = false): Promise<KindRows> {
		if (!force) {
			const cached = rowsByKind.get(next);
			if (cached) return cached;
			const pending = pendingByKind.get(next);
			if (pending) return pending;
		}

		const request = (async () => {
			const latestQuery: { tag: string; sort: 'time' } =
				next === 'movie' ? { tag: '最新', sort: 'time' } : { tag: '热门', sort: 'time' };
			const topQuery: { tag: string; sort: 'rank' } =
				next === 'movie' ? { tag: '豆瓣高分', sort: 'rank' } : { tag: '热门', sort: 'rank' };

			const [hotList, latestList, topList] = await Promise.all([
				searchSubjects({
					type: next,
					tag: '热门',
					sort: 'recommend',
					page_limit: 18,
					refresh: force
				}),
				searchSubjects({ type: next, ...latestQuery, page_limit: 18, refresh: force }),
				searchSubjects({ type: next, ...topQuery, page_limit: 18, refresh: force })
			]);
			const rows: KindRows = {
				hot: hotList.filter((item) => item.cover),
				latest: latestList.filter((item) => item.cover),
				top: topList.filter((item) => item.cover)
			};
			rowsByKind.set(next, rows);
			return rows;
		})();

		pendingByKind.set(next, request);
		try {
			return await request;
		} finally {
			if (pendingByKind.get(next) === request) pendingByKind.delete(next);
		}
	}

	async function loadAnime({ refresh = false }: { refresh?: boolean } = {}): Promise<boolean> {
		if (animeLoaded && !refresh) return true;
		const token = ++animeLoadToken;
		animeLoading = true;
		if (!refresh) animeFailed = false;
		if (!animeRulesStore.loaded && !animeRulesStore.loading) void animeRulesStore.refresh();

		try {
			const [hotRes, calendarRes, topRes] = await Promise.allSettled([
				getTrending({ limit: 18 }, { refresh }),
				getCalendar({ refresh }),
				searchBangumi({ sort: 'rank', tag: '日本', limit: 18 }, { refresh })
			]);
			if (token !== animeLoadToken) return true;

			const freshHot = hotRes.status === 'fulfilled' ? hotRes.value.filter((s) => s.cover) : null;
			const freshCalendar = calendarRes.status === 'fulfilled' ? calendarRes.value : null;
			const freshTop = topRes.status === 'fulfilled' ? topRes.value.filter((s) => s.cover) : null;

			if (refresh) {
				if (freshHot) {
					animeHot = freshHot;
					animeFeaturedId = null;
				}
				if (freshCalendar) animeCalendar = freshCalendar;
				if (freshTop) animeTop = freshTop;
				if (!freshHot && !freshCalendar && !freshTop) return false;
				animeLoaded = true;
				animeFailed = false;
				return true;
			}

			animeHot = freshHot ?? [];
			animeCalendar = freshCalendar ?? [];
			animeTop = freshTop ?? [];
			animeLoaded = hotRes.status === 'fulfilled' || topRes.status === 'fulfilled';
			animeFailed = !animeLoaded;
			return animeLoaded;
		} catch (error) {
			console.error('[Home] Failed to load Bangumi rows:', error);
			if (token === animeLoadToken && !refresh) animeFailed = true;
			return false;
		} finally {
			if (token === animeLoadToken) animeLoading = false;
		}
	}

	async function refreshDouban(next: Chart): Promise<boolean> {
		const previous = rowsByKind.get(next);
		try {
			const pending = pendingByKind.get(next);
			if (pending) await pending.catch(() => {});
			const rows = await fetchKind(next, true);
			if (isEmpty(rows)) {
				if (previous) rowsByKind.set(next, previous);
				else rowsByKind.delete(next);
				return false;
			}
			if (kind !== next) return true;
			applyRows(rows);
			failed = false;
			featuredId = null;
			return true;
		} catch (error) {
			console.error('[Home] Failed to refresh 豆瓣 rows:', error);
			return false;
		}
	}

	async function refresh() {
		if (refreshing) return;
		const current = kind;
		refreshing = true;
		try {
			const ok =
				current === 'anime' ? await loadAnime({ refresh: true }) : await refreshDouban(current);
			if (ok) toast.success('已刷新');
			else
				toast.error(
					current === 'anime' ? '番剧刷新失败，仍显示已有内容' : '刷新失败，仍显示已有内容'
				);
		} finally {
			refreshing = false;
		}
	}

	async function load(next: Chart) {
		const token = ++requestToken;
		const cached = rowsByKind.get(next);
		if (cached) {
			applyRows(cached);
			failed = isEmpty(cached);
			loading = false;
			return;
		}

		loading = true;
		failed = false;
		hot = [];
		latest = [];
		top = [];

		try {
			const rows = await fetchKind(next);
			if (token !== requestToken) return;
			applyRows(rows);
			failed = isEmpty(rows);
		} catch (error) {
			console.error('[Home] Failed to load 豆瓣 rows:', error);
			if (token === requestToken) failed = true;
		} finally {
			if (token === requestToken) loading = false;
		}
	}

	function prefetch(next: Chart) {
		if (rowsByKind.has(next) || pendingByKind.has(next)) return;
		setTimeout(() => {
			void fetchKind(next).catch(() => {});
		}, 1400);
	}

	onMount(async () => {
		if (kind !== 'anime') await load(kind);
		prefetch(kind === 'movie' ? 'tv' : 'movie');
	});

	function changeKind(next: Kind) {
		if (next === kind) return;
		kind = next;
		featuredId = null;
		animeFeaturedId = null;
		if (next === 'anime') {
			void loadAnime();
			return;
		}
		void load(next);
	}
</script>

<div class="mx-auto w-full max-w-[96rem] px-(--page-x) pt-4 pb-10">
	<header class="mb-5 flex items-center justify-between gap-3">
		<div class="min-w-0">
			<h1 class="text-title-1 text-label">发现</h1>
			<p class="mt-0.5 truncate text-footnote text-label-3">
				{kind === 'anime' ? 'Bangumi 热度与每周放送' : '豆瓣热门与高分推荐'}
			</p>
		</div>
		<div class="flex shrink-0 items-center gap-2">
			<SegmentedControl
				options={typeOptions}
				value={kind}
				onchange={(value) => changeKind(value)}
				label="内容类型"
			/>
			<button
				type="button"
				aria-label="刷新"
				title="刷新"
				aria-busy={refreshing}
				disabled={refreshing}
				onclick={() => void refresh()}
				class="press glass grid size-9 shrink-0 place-items-center rounded-full text-label-2 transition-colors hover:text-label disabled:opacity-45 pointer-coarse:size-11"
			>
				<ArrowClockwise
					size={16}
					weight="bold"
					data-spinner={refreshing ? '' : undefined}
					class="pointer-coarse:size-[18px] {refreshing ? 'animate-spin' : ''}"
					aria-hidden="true"
				/>
			</button>
		</div>
	</header>

	{#if kind === 'anime'}
		{#if animeFailed}
			<EmptyState
				icon={FilmSlate}
				title="暂时取不到番剧数据"
				description="Bangumi 没有回答。检查网络连接后重试。"
			>
				{#snippet action()}
					<button
						type="button"
						onclick={() => void loadAnime()}
						class="press inline-flex h-8 items-center rounded-control border border-sep bg-fill/60 px-3.5 text-subhead font-medium text-label transition-colors hover:bg-fill-2 pointer-coarse:h-11"
					>
						重试
					</button>
				{/snippet}
			</EmptyState>
		{:else if animeLoading && animeHot.length === 0}
			<HomeSkeleton label="正在载入番剧推荐" />
		{:else}
			{#if animeFeatured && animeBillboard}
				<HeroBillboard
					headingId="anime-featured-title"
					item={animeBillboard}
					upNext={animeUpNext.map((s) => ({ id: String(s.id), title: s.title, cover: s.cover }))}
					favourited={favouritesStore.has(String(animeFeatured.id), 'bangumi')}
					onPlay={() => openAnime(animeFeatured)}
					onToggleFavourite={() =>
						toggleSubjectFavourite({
							id: String(animeFeatured.id),
							source: 'bangumi',
							title: animeFeatured.title,
							cover: animeFeatured.cover
						})}
					onPromote={(id) => (animeFeaturedId = Number(id))}
				>
					{#snippet extraAction()}
						<button
							type="button"
							onclick={() => goto(resolve('/browse?type=anime'))}
							class="press glass inline-flex h-9 items-center gap-1.5 rounded-control px-3.5 text-body font-medium text-label pointer-coarse:h-11"
						>
							<SquaresFour size={13} aria-hidden="true" />
							全部番剧
						</button>
					{/snippet}
				</HeroBillboard>
			{/if}

			<div class="space-y-8">
				{#each [{ title: '本周热门', items: animeHot.filter((s) => !animeBillboardIds.has(s.id)) }, ...(animeTodayRow ? [{ title: '今日放送', subtitle: `每周放送表 · ${animeTodayRow.label}`, items: animeTodayRow.items }] : []), { title: '高分番剧', items: animeTop }] as shelf (shelf.title)}
					{#if shelf.items.length > 0}
						<Shelf
							title={shelf.title}
							subtitle={shelf.subtitle}
							more={{ label: '全部', onClick: () => goto(resolve('/browse?type=anime')) }}
						>
							{#each shelf.items as subject (subject.id)}
								<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0 snap-start">
									<PosterCard
										title={subject.title}
										art={subject.cover}
										rating={subject.score > 0 ? subject.score.toFixed(1) : ''}
										year={subject.airDate ? subject.airDate.slice(0, 4) : ''}
										genre={subject.platform}
										meta="番剧"
										sub={subject.eps > 0 ? `${subject.eps} 集` : ''}
										contextItems={animeMenu(subject)}
										onclick={() => openAnime(subject)}
									/>
								</div>
							{/each}
						</Shelf>
					{/if}
				{/each}
			</div>
		{/if}
	{:else if loading && hot.length === 0}
		<HomeSkeleton label="正在载入推荐" />
	{:else if failed}
		<EmptyState
			icon={FilmSlate}
			title="暂时取不到豆瓣数据"
			description="检查网络连接后重试。搜索仍然可用。"
		>
			{#snippet action()}
				<button
					type="button"
					onclick={() => void load(kind as Chart)}
					class="press inline-flex h-8 items-center rounded-control border border-sep bg-fill/60 px-3.5 text-subhead font-medium text-label transition-colors hover:bg-fill-2 pointer-coarse:h-11"
				>
					重试
				</button>
			{/snippet}
		</EmptyState>
	{:else}
		{#if featured && doubanBillboard}
			<HeroBillboard
				item={doubanBillboard}
				upNext={upNext.map((s) => ({
					id: s.id,
					title: s.title,
					cover: s.cover,
					referer: 'https://movie.douban.com/'
				}))}
				favourited={favouritesStore.has(featured.id, 'douban')}
				onPlay={() => openSubject(featured)}
				onToggleFavourite={() =>
					toggleSubjectFavourite({
						id: featured.id,
						source: 'douban',
						title: featured.title,
						cover: featured.cover_url || featured.cover
					})}
				onPromote={(id) => (featuredId = id)}
			/>
		{/if}

		<div class="space-y-8">
			{#each [{ title: hotShelfTitle, items: hot.filter((s) => !billboardIds.has(s.id)) }, { title: latestShelfTitle, items: latest }, { title: topShelfTitle, items: top }] as shelf (shelf.title)}
				{#if shelf.items.length > 0}
					<Shelf title={shelf.title} more={{ label: '全部', onClick: () => goto(browseHref) }}>
						{#each shelf.items as subject (subject.id)}
							<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0 snap-start">
								<PosterCard
									title={subject.title}
									art={subject.cover}
									rating={subject.rate}
									meta={kindLabel}
									contextItems={menuFor(subject)}
									onclick={() => openSubject(subject)}
								/>
							</div>
						{/each}
					</Shelf>
				{/if}
			{/each}
		</div>
	{/if}
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />
<AnimeSourcesOverlay
	bind:open={animeOverlayOpen}
	subject={animeSelected}
	bind:played={animePlayed}
/>
