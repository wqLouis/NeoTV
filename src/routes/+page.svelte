<script lang="ts">
	import { onMount, onDestroy } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import {
		Play,
		Heart,
		FilmSlate,
		Copy,
		DownloadSimple,
		SquaresFour,
		ArrowClockwise
	} from 'phosphor-svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { searchSubjects, type DoubanSubject } from '#lib/api/douban';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { favouritesStore } from '#lib/stores/favourites.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import Shelf from '#lib/ui/Shelf.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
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
	import { toast } from 'svelte-sonner';

	type Kind = 'movie' | 'tv' | 'anime';

	/* The 豆瓣 charts only know two kinds; 番剧 runs on Bangumi. */
	type Chart = Exclude<Kind, 'anime'>;

	/* bgm.tv numbers weekdays 1 = 星期一 … 7 = 星期日. */
	const todayWeekday = new Date().getDay() || 7;

	let kind = $state<Kind>('movie');
	let hot = $state<DoubanSubject[]>([]);
	let latest = $state<DoubanSubject[]>([]);
	let top = $state<DoubanSubject[]>([]);
	let loading = $state(true);
	let failed = $state(false);
	/* The manual 刷新: the one path that reads past the cache. */
	let refreshing = $state(false);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);

	/* 番剧: Bangumi discovers the subject, the rule engine supplies the sources. */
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

	const typeOptions = [
		{ value: 'movie' as Kind, label: '电影' },
		{ value: 'tv' as Kind, label: '剧集' },
		{ value: 'anime' as Kind, label: '番剧' }
	];

	const kindLabel = $derived(kind === 'movie' ? '电影' : kind === 'tv' ? '剧集' : '番剧');
	const enabledCount = $derived(
		settingsStore.selectedApis.length + settingsStore.customApis.length
	);

	/* The billboard is the first few titles of the hottest row, and any one of
	   them can be promoted into the frame. */
	let featuredId = $state<string | null>(null);
	const featured = $derived(
		hot.find((subject) => subject.id === featuredId) ??
			latest.find((subject) => subject.id === featuredId) ??
			hot[0] ??
			latest[0] ??
			null
	);
	const featuredRow = $derived(
		featured && hot.some((subject) => subject.id === featured.id) ? hot : latest
	);
	/* Douban hands us the credits with the listing, so the billboard can name the
	   film's makers instead of restating two facts the poster already shows. */
	const credits = $derived(
		[
			featured?.director?.length ? `导演 ${featured.director.slice(0, 2).join(' / ')}` : '',
			featured?.actors?.length ? `主演 ${featured.actors.slice(0, 3).join(' / ')}` : ''
		]
			.filter(Boolean)
			.join(' · ')
	);
	const upNext = $derived(featuredRow.filter((subject) => subject.id !== featured?.id).slice(0, 3));
	const billboardIds = $derived(
		new Set([featured?.id, ...upNext.map((subject) => subject.id)].filter(Boolean) as string[])
	);

	/* The 番剧 billboard is the first trending subject; the fan deals the next three. */
	const animeRuleCount = $derived(animeRulesStore.enabled.length);
	const animeFeatured = $derived(
		animeHot.find((subject) => subject.id === animeFeaturedId) ?? animeHot[0] ?? null
	);
	const animeUpNext = $derived(
		animeHot.filter((subject) => subject.id !== animeFeatured?.id).slice(0, 3)
	);
	const animeBillboardIds = $derived(
		new Set(
			[animeFeatured?.id, ...animeUpNext.map((subject) => subject.id)].filter(Boolean) as number[]
		)
	);
	/* The schedule is Bangumi's own: today's row is what the shelf shows. */
	const animeTodayRow = $derived(animeCalendar.find((row) => row.weekday === todayWeekday) ?? null);
	/* Same three slots as the 豆瓣 billboard — score, kind, one fact about the
	   title — so the two read as one component. Air date and staff sit in the
	   quiet lines below. */
	const animeMeta = $derived(
		animeFeatured
			? ['番剧', animeFeatured.eps > 0 ? `${animeFeatured.eps} 话` : ''].filter(Boolean).join(' · ')
			: ''
	);
	/* Bangumi has no cast list, but it has tags — the quiet credit line. */
	const animeCredits = $derived(animeFeatured ? animeFeatured.tags.slice(0, 4).join(' · ') : '');
	/* `info` repeats the episode count and air date, so only its staff survives. */
	const animeInfoLine = $derived.by(() => {
		const subject = animeFeatured;
		if (!subject?.info) return '';
		const parts = subject.info
			.split('/')
			/* A parenthetical is a publication note, not a credit. */
			.map((part) => part.replace(/[（(][^）)]*[）)]/g, '').trim())
			.filter(Boolean);
		const rest = parts.filter(
			(part) =>
				!/^\d{1,4}\s*[话集]/.test(part) && !/^\d{4}年/.test(part) && part !== subject.platform
		);
		/* The air date leads the credits line: the meta line already carries the
		   kind and the episode count. */
		return [subject.airDate ? `首播 ${subject.airDate}` : '', ...rest.slice(0, 3)]
			.filter(Boolean)
			.join(' · ');
	});

	/* The outgoing cover keeps painting for a beat, so the light cross-fades
	   instead of blinking when the billboard cuts to another title. */
	let washLeaving = $state('');
	let washCut = $state(0);
	let washTimer = 0;

	function motionAllowed(): boolean {
		return (
			!matchMedia('(prefers-reduced-motion: reduce)').matches &&
			document.documentElement.dataset.perf !== 'low'
		);
	}

	function promote(subject: DoubanSubject) {
		if (!featured || featured.id === subject.id) return;
		if (motionAllowed()) {
			washLeaving = featured.cover;
			washCut += 1;
			clearTimeout(washTimer);
			washTimer = window.setTimeout(() => (washLeaving = ''), 860);
		}
		featuredId = subject.id;
	}

	/* The same cut on the 番剧 billboard: the outgoing cover keeps painting a beat. */
	function promoteAnime(subject: BangumiSubject) {
		if (!animeFeatured || animeFeatured.id === subject.id) return;
		if (motionAllowed()) {
			washLeaving = animeFeatured.cover;
			washCut += 1;
			clearTimeout(washTimer);
			washTimer = window.setTimeout(() => (washLeaving = ''), 860);
		}
		animeFeaturedId = subject.id;
	}

	onDestroy(() => clearTimeout(washTimer));

	/*
	 * Pointer depth: a pointer over the billboard leans the poster and trails the
	 * ambient field a few px behind it. Fine pointers only — on touch the same
	 * gesture would fight scrolling — and rAF-throttled, so it costs one style
	 * write per frame and nothing else.
	 */
	function pointerDepth(node: HTMLElement) {
		let frame = 0;

		const reset = () => {
			node.style.setProperty('--px', '0');
			node.style.setProperty('--py', '0');
		};

		const onMove = (event: PointerEvent) => {
			if (event.pointerType !== 'mouse' || !motionAllowed()) return;
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => {
				const rect = node.getBoundingClientRect();
				node.style.setProperty('--px', ((event.clientX - rect.left) / rect.width - 0.5).toFixed(3));
				node.style.setProperty('--py', ((event.clientY - rect.top) / rect.height - 0.5).toFixed(3));
			});
		};

		node.addEventListener('pointermove', onMove, { passive: true });
		node.addEventListener('pointerleave', reset);

		return {
			destroy() {
				cancelAnimationFrame(frame);
				node.removeEventListener('pointermove', onMove);
				node.removeEventListener('pointerleave', reset);
			}
		};
	}

	function openSubject(subject: DoubanSubject) {
		selected = subject;
		overlayOpen = true;
	}

	function toggleFavourite(subject: DoubanSubject) {
		if (favouritesStore.has(subject.id, 'douban')) {
			favouritesStore.remove(subject.id, 'douban');
			toast.success('已取消收藏');
			return;
		}
		favouritesStore.add({
			id: subject.id,
			title: subject.title,
			cover: subject.cover_url || subject.cover,
			source: 'douban'
		});
		toast.success('已加入收藏');
	}

	/* Bangumi subjects and Douban subjects share the store but never the source
	   key, so the same numeric id can name two different shows safely. */
	function toggleFavouriteAnime(subject: BangumiSubject) {
		const id = String(subject.id);
		if (favouritesStore.has(id, 'bangumi')) {
			favouritesStore.remove(id, 'bangumi');
			toast.success('已取消收藏');
			return;
		}
		favouritesStore.add({
			id,
			title: subject.title,
			cover: subject.cover,
			source: 'bangumi'
		});
		toast.success('已加入收藏');
	}

	function menuFor(subject: DoubanSubject): MenuItem[] {
		const favourited = favouritesStore.has(subject.id, 'douban');
		return [
			{ id: 'sources', label: '查看片源', icon: Play, onSelect: () => openSubject(subject) },
			{
				id: 'download',
				label: '下载',
				icon: DownloadSimple,
				onSelect: () => void downloadSubjectFromMenu(subject)
			},
			{
				id: 'favourite',
				label: favourited ? '取消收藏' : '加入收藏',
				icon: Heart,
				onSelect: () => toggleFavourite(subject)
			},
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

	let requestToken = 0;

	interface KindRows {
		hot: DoubanSubject[];
		latest: DoubanSubject[];
		top: DoubanSubject[];
	}

	/* One entry per kind, so switching tabs never shows the other kind's rows
	   and never waits on the network twice. */
	const rowsByKind = new SvelteMap<Kind, KindRows>();
	const pendingByKind = new SvelteMap<Kind, Promise<KindRows>>();

	const hotShelfTitle = $derived(kind === 'movie' ? '热门电影' : '热门剧集');
	const latestShelfTitle = $derived(kind === 'movie' ? '最新上架' : '最新剧集');
	const topShelfTitle = $derived(kind === 'movie' ? '豆瓣高分' : '高分剧集');
	/* The browse page defaults to 电影, so every shelf link has to say otherwise. */
	const browseHref = $derived(kind === 'movie' ? resolve('/browse') : resolve('/browse?type=tv'));

	function isEmpty(rows: KindRows): boolean {
		return rows.hot.length === 0 && rows.latest.length === 0 && rows.top.length === 0;
	}

	function applyRows(rows: KindRows) {
		hot = rows.hot;
		latest = rows.latest;
		top = rows.top;
	}

	/* `force` is the manual refresh: skip the in-memory copy and the request
	   already on its way, ask 豆瓣 again, and overwrite the entry either way — a
	   later tab switch must show the refreshed rows, not fetch again. */
	async function fetchKind(next: Chart, force = false): Promise<KindRows> {
		if (!force) {
			const cached = rowsByKind.get(next);
			if (cached) return cached;
			const pending = pendingByKind.get(next);
			if (pending) return pending;
		}

		const request = (async () => {
			/* 豆瓣 only serves 最新 / 豆瓣高分 for movies; TV charts use 热门
			   with the matching sort, or those rows come back empty. */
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
			/* A forced request may have replaced this one; only its own write is
			   still waiting on it. */
			if (pendingByKind.get(next) === request) pendingByKind.delete(next);
		}
	}

	/*
	 * Bangumi rows are independent of the 豆瓣 charts, so they are fetched once
	 * and kept: switching 番剧 ⇄ 电影 ⇄ 番剧 never waits on the network twice.
	 * The three calls settle separately — one bad row must not blank the page.
	 */
	async function loadAnime({ refresh = false }: { refresh?: boolean } = {}): Promise<boolean> {
		if (animeLoaded && !refresh) return true;
		const token = ++animeLoadToken;
		animeLoading = true;
		if (!refresh) animeFailed = false;

		/* Warm the installed rules for the source panel's search. */
		if (!animeRulesStore.loaded && !animeRulesStore.loading) void animeRulesStore.refresh();

		try {
			const [hot, calendar, top] = await Promise.allSettled([
				getTrending({ limit: 18 }, { refresh }),
				getCalendar({ refresh }),
				searchBangumi({ sort: 'rank', tag: '日本', limit: 18 }, { refresh })
			]);
			if (token !== animeLoadToken) return true;

			const freshHot = hot.status === 'fulfilled' ? hot.value.filter((s) => s.cover) : null;
			const freshCalendar = calendar.status === 'fulfilled' ? calendar.value : null;
			const freshTop = top.status === 'fulfilled' ? top.value.filter((s) => s.cover) : null;

			if (refresh) {
				/* A refresh replaces only what it actually got: a row that failed
				   keeps its old posters instead of blanking the page. */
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
			animeLoaded = hot.status === 'fulfilled' || top.status === 'fulfilled';
			animeFailed = !animeLoaded;
			if (!animeLoaded) console.warn('[Home] Bangumi rows unavailable');
			return animeLoaded;
		} catch (error) {
			console.error('[Home] Failed to load Bangumi rows:', error);
			if (token === animeLoadToken && !refresh) animeFailed = true;
			return false;
		} finally {
			if (token === animeLoadToken) animeLoading = false;
		}
	}

	/*
	 * The 豆瓣 half of 刷新: the rows on screen, from the network. The old rows
	 * stay up while it runs — this is a re-read, not a navigation — and stay up
	 * if it fails, with a toast instead of an empty page.
	 */
	async function refreshDouban(next: Chart): Promise<boolean> {
		const previous = rowsByKind.get(next);
		try {
			/* Let a request already on its way land first: two writers for the same
			   entry would leave whichever finished last. */
			const pending = pendingByKind.get(next);
			if (pending) await pending.catch(() => {});

			const rows = await fetchKind(next, true);
			if (isEmpty(rows)) {
				/* An all-empty chart is not an answer worth replacing the page with. */
				if (previous) rowsByKind.set(next, previous);
				else rowsByKind.delete(next);
				return false;
			}
			/* The tab changed while this was in flight: the entry is already warm,
			   so the switch back shows it. */
			if (kind !== next) return true;

			applyRows(rows);
			failed = false;
			/* The billboard leads with the new first title, not the one from the copy
			   that was just replaced. */
			featuredId = null;
			return true;
		} catch (error) {
			console.error('[Home] Failed to refresh 豆瓣 rows:', error);
			return false;
		}
	}

	/* 刷新 refreshes what is on screen: the 豆瓣 rows, or the Bangumi ones. */
	async function refresh() {
		if (refreshing) return;
		const current = kind;
		refreshing = true;
		try {
			const ok =
				current === 'anime' ? await loadAnime({ refresh: true }) : await refreshDouban(current);
			if (ok) {
				toast.success('已刷新');
			} else {
				toast.error(
					current === 'anime' ? '番剧刷新失败，仍显示已有内容' : '刷新失败，仍显示已有内容'
				);
			}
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
		/* Clear the other kind immediately: stale posters under a new heading
		   read as the wrong content rather than as loading. */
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

	/* Warm the other tab after the first paint so 电影 ⇄ 剧集 is instant. */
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
		/* 番剧 does not use the 豆瓣 directory at all. */
		if (next === 'anime') {
			void loadAnime();
			return;
		}
		load(next);
	}

	function openAnime(subject: BangumiSubject) {
		animeSelected = subject;
		animeOverlayOpen = true;
	}

	function animeRating(subject: BangumiSubject): string {
		return subject.score > 0 ? subject.score.toFixed(1) : '';
	}

	function animeMenu(subject: BangumiSubject): MenuItem[] {
		const favourited = favouritesStore.has(String(subject.id), 'bangumi');
		return [
			{ id: 'sources', label: '查找片源', icon: Play, onSelect: () => openAnime(subject) },
			{
				id: 'favourite',
				label: favourited ? '取消收藏' : '加入收藏',
				icon: Heart,
				onSelect: () => toggleFavouriteAnime(subject)
			},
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

<svelte:window
	onkeydown={(event) => {
		if (event.key === 'Escape' && overlayOpen) overlayOpen = false;
	}}
/>

<div class="mx-auto w-full max-w-[96rem] px-(--page-x) pt-4 pb-10">
	<!--
		The tab capsule never wraps under the title: the copy block is what
		shrinks (its subtitle truncates), so three destinations still fit on one
		line at 320px.
	-->
	<header class="mb-5 flex items-center justify-between gap-3">
		<div class="min-w-0">
			<h1 class="text-title-1 text-label">发现</h1>
			<!-- The short form is what fits beside three tabs on a 320px phone; the
			     long one returns as soon as there is room. -->
			<p class="mt-0.5 truncate text-[11px] text-label-3">
				{#if kind === 'anime'}
					<span class="sm:hidden">Bangumi 热度</span>
					<span class="hidden sm:inline">
						Bangumi 热度与放送表{animeRuleCount > 0 ? `，${animeRuleCount} 条规则可播放` : ''}
					</span>
				{:else}
					<span class="sm:hidden">豆瓣推荐</span>
					<span class="hidden sm:inline">豆瓣推荐，{enabledCount} 条片源待比对</span>
				{/if}
			</p>
		</div>
		<div class="flex shrink-0 items-center gap-2">
			<SegmentedControl
				options={typeOptions}
				value={kind}
				onchange={(value) => changeKind(value)}
				label="内容类型"
			/>
			<!--
				Quiet on purpose: a warm start is the normal case, so re-reading is an
				afterthought — the same glass disc as the toolbar's icon buttons, not
				a second primary action beside the tabs.
			-->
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
				description="Bangumi 没有回答。检查网络连接后重试，番剧规则与片源不受影响。"
			>
				{#snippet action()}
					<button
						type="button"
						onclick={() => void loadAnime()}
						class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
					>
						重试
					</button>
				{/snippet}
			</EmptyState>
		{:else if animeLoading && animeHot.length === 0}
			<!-- The skeleton wears the geometry the 番剧 page is about to take. -->
			<div class="animate-fade" aria-busy="true" aria-label="正在载入番剧推荐">
				<div
					class="billboard relative mx-auto mb-9 flex max-w-[74rem] flex-col justify-center overflow-hidden rounded-[20px] bg-elev/70 xl:h-[24rem]"
					style="--fan-count: 3"
				>
					<div
						class="billboard-body relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8 xl:h-full xl:p-0"
					>
						<div
							class="billboard-spine skeleton hidden aspect-2/3 w-[8rem] shrink-0 rounded-[12px] sm:block sm:w-[9rem] lg:w-[11rem] xl:h-full xl:w-auto xl:rounded-none"
						></div>
						<div class="billboard-copy-col min-w-0 flex-1">
							<div class="skeleton h-8 w-[min(18rem,65%)] rounded-full sm:h-9 lg:h-10"></div>
							<div class="skeleton mt-2.5 h-[17px] w-[min(13rem,45%)] rounded-full"></div>
							<div class="skeleton mt-1.5 h-[15px] w-[min(20rem,72%)] rounded-full"></div>
							<div class="mt-4 flex gap-2">
								<div class="skeleton h-9 w-[7.25rem] rounded-[9px]"></div>
								<div class="skeleton h-9 w-[5.5rem] rounded-[9px]"></div>
							</div>
						</div>
					</div>
				</div>

				<div class="space-y-8">
					{#each ['a', 'b', 'c'] as row (row)}
						<section>
							<header class="mb-2 flex items-end justify-between">
								<div class="skeleton h-[1.375rem] w-[7rem] rounded-full"></div>
								<div class="skeleton h-3 w-8 rounded-full"></div>
							</header>
							<div
								class="flex gap-3 overflow-hidden [mask-image:linear-gradient(to_right,black_90%,transparent)] pl-6"
							>
								{#each Array.from({ length: 10 }, (_, i) => i) as index (index)}
									<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0">
										<div class="skeleton aspect-2/3 w-full rounded-[12px]"></div>
										<div class="skeleton mt-[7px] h-[13px] w-4/5 rounded-full"></div>
										<div class="skeleton mt-[5px] h-[11px] w-2/5 rounded-full"></div>
									</div>
								{/each}
							</div>
						</section>
					{/each}
				</div>
			</div>
		{:else}
			{#if animeFeatured}
				<section aria-labelledby="anime-featured-title" class="animate-rise mb-9">
					<figure
						style="--fan-count: {animeUpNext.length}"
						class="billboard relative mx-auto flex min-h-[13rem] max-w-[74rem] flex-col justify-center overflow-hidden rounded-[20px] bg-elev shadow-panel sm:min-h-[15rem] lg:rounded-[22px] xl:h-[24rem]"
						use:pointerDepth
					>
						<div class="billboard-ambient" aria-hidden="true">
							{#key animeFeatured.id}
								<div class="billboard-wash">
									<CachedImage
										src={animeFeatured.cover}
										alt=""
										class="billboard-wash-art bg-transparent"
										lazy={false}
										priority
									/>
								</div>
							{/key}
							{#if washLeaving}
								{#key washCut}
									<div class="billboard-wash billboard-wash--leaving">
										<CachedImage
											src={washLeaving}
											alt=""
											class="billboard-wash-art bg-transparent"
											lazy={false}
										/>
									</div>
								{/key}
							{/if}
						</div>
						<div class="billboard-sheen" aria-hidden="true"></div>
						<div class="billboard-scrim" aria-hidden="true"></div>

						<div
							class="billboard-body relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8 xl:h-full xl:p-0"
						>
							<button
								type="button"
								onclick={() => openAnime(animeFeatured)}
								class="billboard-poster hidden aspect-2/3 w-[8rem] shrink-0 overflow-hidden rounded-[12px] shadow-float outline-none focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent sm:block sm:w-[9rem] lg:w-[11rem] xl:h-full xl:w-auto xl:rounded-none xl:shadow-none"
								aria-label={`查看《${animeFeatured.title}》的播放源`}
							>
								<CachedImage
									src={animeFeatured.cover}
									alt={animeFeatured.title}
									class="aspect-2/3 w-full object-cover"
									lazy={false}
									priority
								/>
							</button>

							<div class="billboard-copy-col min-w-0 flex-1">
								<div aria-live="polite">
									{#key animeFeatured.id}
										<div class="billboard-copy">
											<h2
												id="anime-featured-title"
												class="text-shadow-hero text-[1.75rem] leading-[1.06] font-bold tracking-[-0.025em] text-balance text-label sm:text-[2.125rem] lg:text-[2.5rem] xl:text-[2.75rem] 2xl:text-[3rem]"
											>
												{animeFeatured.title}
											</h2>
											<div
												class="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-label-2 sm:text-[12.5px]"
											>
												{#if animeFeatured.score > 0}
													<span class="font-semibold text-accent-text">
														Bangumi {animeFeatured.score.toFixed(1)}
													</span>
												{/if}
												{#if animeMeta}
													<span>{animeMeta}</span>
												{/if}
											</div>
											{#if animeCredits}
												<p
													class="mt-1.5 max-w-[46ch] truncate text-[11.5px] text-label-3 sm:text-[12px]"
												>
													{animeCredits}
												</p>
											{/if}
											{#if animeInfoLine}
												<p class="mt-0.5 max-w-[46ch] truncate text-[11px] text-label-3">
													{animeInfoLine}
												</p>
											{/if}
										</div>
									{/key}
								</div>

								<div class="mt-4 flex flex-wrap items-center gap-2">
									<button
										type="button"
										onclick={() => openAnime(animeFeatured)}
										class="press group/play inline-flex h-9 items-center gap-1.5 rounded-[9px] bg-accent px-4 text-[13px] font-semibold text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.4),0_4px_14px_-6px_rgba(0,0,0,0.55)] transition-[filter] hover:brightness-105"
									>
										<Play
											size={13}
											weight="fill"
											class="transition-transform duration-(--dur-2) ease-(--ease-standard) group-hover/play:translate-x-0.5"
											aria-hidden="true"
										/>
										查看片源
									</button>
									<button
										type="button"
										onclick={() => toggleFavouriteAnime(animeFeatured)}
										class="press glass inline-flex h-9 items-center gap-1.5 rounded-[9px] px-3.5 text-[13px] font-medium text-label"
										aria-pressed={favouritesStore.has(String(animeFeatured.id), 'bangumi')}
									>
										<Heart
											size={14}
											weight={favouritesStore.has(String(animeFeatured.id), 'bangumi')
												? 'fill'
												: 'regular'}
											class={favouritesStore.has(String(animeFeatured.id), 'bangumi')
												? 'text-accent'
												: ''}
											aria-hidden="true"
										/>
										收藏
									</button>
									<button
										type="button"
										onclick={() => goto(resolve('/browse?type=anime'))}
										class="press glass inline-flex h-9 items-center gap-1.5 rounded-[9px] px-3.5 text-[13px] font-medium text-label"
									>
										<SquaresFour size={13} aria-hidden="true" />
										全部番剧
									</button>
								</div>

								{#if animeUpNext.length > 0}
									<ul class="billboard-fan" aria-label="换一部推荐">
										{#each animeUpNext as sibling (sibling.id)}
											<li class="billboard-fan-item">
												<button
													type="button"
													onclick={() => promoteAnime(sibling)}
													class="billboard-fan-button"
													aria-label={`推荐《${sibling.title}》`}
													title={sibling.title}
												>
													<CachedImage src={sibling.cover} alt="" class="size-full" />
												</button>
											</li>
										{/each}
									</ul>
								{/if}
							</div>
						</div>
					</figure>
				</section>
			{/if}

			<div class="space-y-8">
				{#if animeHot.length > 0}
					<Shelf
						title="本周热门"
						more={{ label: '全部', onClick: () => goto(resolve('/browse?type=anime')) }}
					>
						{#each animeHot.filter((subject) => !animeBillboardIds.has(subject.id)) as subject (subject.id)}
							<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0 snap-start">
								<PosterCard
									title={subject.title}
									art={subject.cover}
									rating={animeRating(subject)}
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

				{#if animeTodayRow && animeTodayRow.items.length > 0}
					<Shelf
						title="今日放送"
						subtitle={`每周放送表 · ${animeTodayRow.label}`}
						more={{ label: '全部', onClick: () => goto(resolve('/browse?type=anime')) }}
					>
						{#each animeTodayRow.items as subject (subject.id)}
							<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0 snap-start">
								<PosterCard
									title={subject.title}
									art={subject.cover}
									rating={animeRating(subject)}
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

				{#if animeTop.length > 0}
					<Shelf
						title="高分番剧"
						more={{ label: '全部', onClick: () => goto(resolve('/browse?type=anime')) }}
					>
						{#each animeTop as subject (subject.id)}
							<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0 snap-start">
								<PosterCard
									title={subject.title}
									art={subject.cover}
									rating={animeRating(subject)}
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
			</div>
		{/if}
	{:else}
		{#if featured}
			<section aria-labelledby="featured-title" class="animate-rise mb-9">
				<figure
					style="--fan-count: {upNext.length}"
					class="billboard relative mx-auto flex min-h-[13rem] max-w-[74rem] flex-col justify-center overflow-hidden rounded-[20px] bg-elev shadow-panel sm:min-h-[15rem] lg:rounded-[22px] xl:h-[24rem]"
					use:pointerDepth
				>
					<!-- The poster's own light, spilled behind the composition. -->
					<div class="billboard-ambient" aria-hidden="true">
						{#key featured.id}
							<div class="billboard-wash">
								<CachedImage
									src={featured.cover}
									alt=""
									class="billboard-wash-art bg-transparent"
									referer="https://movie.douban.com/"
									lazy={false}
									priority
								/>
							</div>
						{/key}
						{#if washLeaving}
							{#key washCut}
								<div class="billboard-wash billboard-wash--leaving">
									<CachedImage
										src={washLeaving}
										alt=""
										class="billboard-wash-art bg-transparent"
										referer="https://movie.douban.com/"
										lazy={false}
									/>
								</div>
							{/key}
						{/if}
					</div>
					<div class="billboard-sheen" aria-hidden="true"></div>
					<div class="billboard-scrim" aria-hidden="true"></div>

					<div
						class="billboard-body relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8 xl:h-full xl:p-0"
					>
						<button
							type="button"
							onclick={() => openSubject(featured)}
							class="billboard-poster hidden aspect-2/3 w-[8rem] shrink-0 overflow-hidden rounded-[12px] shadow-float outline-none focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent sm:block sm:w-[9rem] lg:w-[11rem] xl:h-full xl:w-auto xl:rounded-none xl:shadow-none"
							aria-label={`查看《${featured.title}》的播放源`}
						>
							<CachedImage
								src={featured.cover}
								alt={featured.title}
								class="aspect-2/3 w-full object-cover"
								referer="https://movie.douban.com/"
								lazy={false}
								priority
							/>
						</button>

						<div class="billboard-copy-col min-w-0 flex-1">
							<div aria-live="polite">
								{#key featured.id}
									<div class="billboard-copy">
										<h2
											id="featured-title"
											class="text-shadow-hero text-[1.75rem] leading-[1.06] font-bold tracking-[-0.025em] text-balance text-label sm:text-[2.125rem] lg:text-[2.5rem] xl:text-[2.75rem] 2xl:text-[3rem]"
										>
											{featured.title}
										</h2>
										<div
											class="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-label-2 sm:text-[12.5px]"
										>
											{#if featured.rate}
												<span class="font-semibold text-accent-text">豆瓣 {featured.rate}</span>
											{/if}
											<span>{kindLabel}</span>
											<span class="text-label-3">{enabledCount} 个片源待比对</span>
										</div>
										{#if credits}
											<p
												class="mt-1.5 max-w-[46ch] truncate text-[11.5px] text-label-3 sm:text-[12px]"
											>
												{credits}
											</p>
										{/if}
									</div>
								{/key}
							</div>

							<div class="mt-4 flex flex-wrap items-center gap-2">
								<button
									type="button"
									onclick={() => openSubject(featured)}
									class="press group/play inline-flex h-9 items-center gap-1.5 rounded-[9px] bg-accent px-4 text-[13px] font-semibold text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.4),0_4px_14px_-6px_rgba(0,0,0,0.55)] transition-[filter] hover:brightness-105"
								>
									<Play
										size={13}
										weight="fill"
										class="transition-transform duration-(--dur-2) ease-(--ease-standard) group-hover/play:translate-x-0.5"
										aria-hidden="true"
									/>
									查看片源
								</button>
								<button
									type="button"
									onclick={() => toggleFavourite(featured)}
									class="press glass inline-flex h-9 items-center gap-1.5 rounded-[9px] px-3.5 text-[13px] font-medium text-label"
									aria-pressed={favouritesStore.has(featured.id, 'douban')}
								>
									<Heart
										size={14}
										weight={favouritesStore.has(featured.id, 'douban') ? 'fill' : 'regular'}
										class={favouritesStore.has(featured.id, 'douban') ? 'text-accent' : ''}
										aria-hidden="true"
									/>
									收藏
								</button>
							</div>

							{#if upNext.length > 0}
								<!-- Three real titles from the same row: the frame is a chooser, not a banner. -->
								<ul class="billboard-fan" aria-label="换一部推荐">
									{#each upNext as sibling (sibling.id)}
										<li class="billboard-fan-item">
											<button
												type="button"
												onclick={() => promote(sibling)}
												class="billboard-fan-button"
												aria-label={`推荐《${sibling.title}》`}
												title={sibling.title}
											>
												<CachedImage
													src={sibling.cover}
													alt=""
													class="size-full"
													referer="https://movie.douban.com/"
												/>
											</button>
										</li>
									{/each}
								</ul>
							{/if}
						</div>
					</div>
				</figure>
			</section>
		{/if}

		{#if loading && hot.length === 0}
			<!-- The skeleton has to have the shape the page is about to take: hero,
		     then shelves of the same card size and caption heights. -->
			<div class="animate-fade" aria-busy="true" aria-label="正在载入推荐">
				<!-- Same boxes as the real billboard: `.billboard` supplies the card and
			     hand metrics, so the skeleton wears the geometry the data will take. -->
				<div
					class="billboard relative mx-auto mb-9 flex max-w-[74rem] flex-col justify-center overflow-hidden rounded-[20px] bg-elev/70 xl:h-[24rem]"
					style="--fan-count: 3"
				>
					<div
						class="billboard-body relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8 xl:h-full xl:p-0"
					>
						<div
							class="billboard-spine skeleton hidden aspect-2/3 w-[8rem] shrink-0 rounded-[12px] sm:block sm:w-[9rem] lg:w-[11rem] xl:h-full xl:w-auto xl:rounded-none"
						></div>
						<div class="billboard-copy-col min-w-0 flex-1">
							<div class="skeleton h-8 w-[min(18rem,65%)] rounded-full sm:h-9 lg:h-10"></div>
							<div class="skeleton mt-2.5 h-[17px] w-[min(13rem,45%)] rounded-full"></div>
							<div class="skeleton mt-1.5 h-[15px] w-[min(20rem,72%)] rounded-full"></div>
							<div class="mt-4 flex gap-2">
								<div class="skeleton h-9 w-[7.25rem] rounded-[9px]"></div>
								<div class="skeleton h-9 w-[5.5rem] rounded-[9px]"></div>
							</div>
							<ul class="billboard-fan" aria-hidden="true">
								{#each [0, 1, 2] as card (card)}
									<li class="billboard-fan-item">
										<div class="skeleton aspect-2/3 w-[var(--card)] rounded-[9px]"></div>
									</li>
								{/each}
							</ul>
						</div>
					</div>
				</div>

				<div class="space-y-8">
					{#each ['a', 'b', 'c'] as row (row)}
						<section>
							<header class="mb-2 flex items-end justify-between">
								<div class="skeleton h-[1.375rem] w-[7rem] rounded-full"></div>
								<div class="skeleton h-3 w-8 rounded-full"></div>
							</header>
							<div
								class="flex gap-3 overflow-hidden [mask-image:linear-gradient(to_right,black_90%,transparent)] pl-6"
							>
								{#each Array.from({ length: 10 }, (_, i) => i) as index (index)}
									<div class="w-[clamp(7rem,8.2vw,10rem)] shrink-0">
										<div class="skeleton aspect-2/3 w-full rounded-[12px]"></div>
										<div class="skeleton mt-[7px] h-[13px] w-4/5 rounded-full"></div>
										<div class="skeleton mt-[5px] h-[11px] w-2/5 rounded-full"></div>
									</div>
								{/each}
							</div>
						</section>
					{/each}
				</div>
			</div>
		{:else if failed}
			<EmptyState
				icon={FilmSlate}
				title="暂时取不到豆瓣数据"
				description="检查网络连接后重试。搜索仍然可用。"
			/>
		{:else}
			<div class="space-y-8">
				{#if hot.length > 0}
					<Shelf title={hotShelfTitle} more={{ label: '全部', onClick: () => goto(browseHref) }}>
						{#each hot.filter((subject) => !billboardIds.has(subject.id)) as subject (subject.id)}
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

				{#if latest.length > 0}
					<Shelf title={latestShelfTitle} more={{ label: '全部', onClick: () => goto(browseHref) }}>
						{#each latest as subject (subject.id)}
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

				{#if top.length > 0}
					<Shelf title={topShelfTitle} more={{ label: '全部', onClick: () => goto(browseHref) }}>
						{#each top as subject (subject.id)}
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
			</div>
		{/if}
	{/if}
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />
<AnimeSourcesOverlay
	bind:open={animeOverlayOpen}
	subject={animeSelected}
	bind:played={animePlayed}
/>
