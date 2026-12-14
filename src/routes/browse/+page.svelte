<script lang="ts">
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import {
		ArrowClockwise,
		ArrowUp,
		Compass,
		DownloadSimple,
		FunnelSimple,
		X,
		PushPin
	} from 'phosphor-svelte';
	import { searchDouban, searchSubjects, type DoubanSubject } from '#lib/api/douban';
	import { DOUBAN_CHART_GENRE_IDS } from '#lib/api/constants';
	import { BANGUMI_SORTS, BANGUMI_TAG_CHOICES, type BangumiSort } from '#lib/api/bangumi';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Chip from '#lib/ui/Chip.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import PosterGrid from '#lib/components/PosterGrid.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import AnimeDiscover from '#lib/mods/anime/AnimeDiscover.svelte';
	import { pinsStore } from '#lib/stores/pins.svelte';
	import { shellStore } from '#lib/stores/shell.svelte';
	import { toast } from 'svelte-sonner';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import type { MenuItem } from '#lib/ui/menu-types';
	import { downloadSubjectFromMenu } from '#lib/utils/download-actions';
	import { buildSubjectMenu } from '#lib/utils/subject-menu';

	type Kind = 'movie' | 'tv' | 'anime';
	type Sort = 'T' | 'R' | 'S';

	const PAGE_SIZE = 24;

	const typeOptions = [
		{ value: 'movie' as Kind, label: '电影' },
		{ value: 'tv' as Kind, label: '剧集' },
		{ value: 'anime' as Kind, label: '番剧' }
	];

	const sortOptions: { value: Sort; label: string }[] = [
		{ value: 'T', label: '热门' },
		{ value: 'R', label: '最新' },
		{ value: 'S', label: '高分' }
	];

	const genres = Object.keys(DOUBAN_CHART_GENRE_IDS);
	/*
	 * `new_search_subjects` is a movie endpoint: it returns films whatever `type`
	 * says. TV therefore goes through `search_subjects`, which understands these
	 * category tags (and no country/score filters).
	 */
	const tvTags = ['国产剧', '美剧', '英剧', '韩剧', '日剧', '港剧', '纪录片', '综艺'];
	const sortToSubjectSort: Record<Sort, 'recommend' | 'time' | 'rank'> = {
		T: 'recommend',
		R: 'time',
		S: 'rank'
	};
	const countries = [
		'中国大陆',
		'美国',
		'日本',
		'韩国',
		'香港',
		'台湾',
		'英国',
		'法国',
		'德国',
		'意大利',
		'西班牙',
		'印度',
		'泰国'
	];
	/* 番剧 runs on Bangumi, so its sort, tag, score and year are their own set. */
	const animeTags = BANGUMI_TAG_CHOICES.filter((choice) => choice.value !== '');
	const currentYear = new Date().getFullYear();
	/* 9 stops (index 0..8): 0 = 不限, 1..8 = last 8 years, so 5 ticks land at exact 0/25/50/75/100%. */
	const animeYears = Array.from({ length: 8 }, (_, i) => currentYear - 7 + i);
	const animeYearOptions = [
		{ value: '', label: '全部年份' },
		...animeYears.map((y) => ({ value: String(y), label: `${y} 年` }))
	];

	/* 9 stops (index 0..8): 0 = 不限, 1..8 = 6.0..9.5 in 0.5 steps; ticks at 0/25/50/75/100%. */
	const RATING_STOPS = [0, 6, 6.5, 7, 7.5, 8, 8.5, 9, 9.5] as const;

	let kind = $state<Kind>('movie');
	let sort = $state<Sort>('T');
	let genre = $state('');
	let country = $state('');
	let range = $state('0,10');

	let animeSort = $state<BangumiSort>('heat');
	let tag = $state('');
	let score = $state('');
	let year = $state('');

	let items = $state<DoubanSubject[]>([]);
	let loading = $state(true);
	let loadingMore = $state(false);
	let failed = $state(false);
	/* A manual refresh: the button spins, the rows stay until new ones land. */
	let refreshing = $state(false);
	/* Bumped on refresh, so the 番剧 grid (which pages itself) reloads its first page. */
	let animeRefresh = $state(0);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);

	let token = 0;
	let hasMore = $state(true);
	/* Raw rows already asked for. Cards are filtered (no cover, duplicates), so
	   the grid length is *not* a valid page offset: Douban would replay rows and
	   the run would end early on a page of nothing but duplicates. */
	let offset = 0;
	let showScrollTop = $state(false);
	let pageEl = $state<HTMLDivElement | null>(null);

	/* Touch filtering: the three selects are unusable on a phone, so compact
	   widths get one button opening a chip sheet instead. */
	let filtersOpen = $state(false);
	let filterDialog = $state<HTMLDialogElement | null>(null);

	const hasSidebar = $derived(shellStore.mode === 'sidebar');

	function parseMinRating(value: string): number {
		const raw = Number(value.split(',')[0]);
		if (!Number.isFinite(raw) || raw <= 0) return 0;
		return Math.min(9.5, Math.max(6, Math.round(raw * 2) / 2));
	}

	function ratingToStopIndex(min: number): number {
		if (min <= 0) return 0;
		const exact = RATING_STOPS.findIndex((stop) => stop >= min);
		return exact === -1 ? RATING_STOPS.length - 1 : exact;
	}

	function formatMinRating(min: number): string {
		return min > 0 ? `${min.toFixed(1)} 分以上` : '全部评分';
	}

	let draftRatingIndex = $derived(
		ratingToStopIndex(kind === 'anime' ? parseMinRating(score) : parseMinRating(range))
	);
	const draftRating = $derived(RATING_STOPS[draftRatingIndex] ?? 0);
	let draftYearIndex = $derived(
		year
			? Math.max(
					0,
					animeYearOptions.findIndex((entry) => entry.value === year)
				)
			: 0
	);

	function commitRatingIndex(idx: number) {
		const min = RATING_STOPS[idx] ?? 0;
		if (kind === 'anime') {
			apply({ score: min > 0 ? String(min) : '' });
		} else {
			apply({ range: min > 0 ? `${min},10` : '0,10' });
		}
	}

	const ratingTier = $derived.by(() => {
		const v = draftRating;
		if (v <= 0)
			return {
				label: '全部评分',
				fill: 'var(--fill-3)',
				glow: 'transparent',
				textClass: 'text-label-3',
				shimmer: false
			};
		if (v < 7)
			return {
				label: `${v.toFixed(1)} 分以上`,
				fill: 'linear-gradient(90deg, #38bdf8, #0284c7)',
				glow: 'rgba(56, 189, 248, 0.35)',
				textClass: 'text-sky-600 dark:text-sky-400',
				shimmer: false
			};
		if (v < 8)
			return {
				label: `${v.toFixed(1)}+ · 值得一试`,
				fill: 'linear-gradient(90deg, #34d399, #059669)',
				glow: 'rgba(16, 185, 129, 0.38)',
				textClass: 'text-emerald-600 dark:text-emerald-400',
				shimmer: false
			};
		if (v < 9)
			return {
				label: `${v.toFixed(1)}+ · 口碑佳作`,
				fill: 'linear-gradient(90deg, #fbbf24, #f59e0b)',
				glow: 'rgba(245, 158, 11, 0.45)',
				textClass: 'text-accent-text',
				shimmer: false
			};
		if (v < 9.5)
			return {
				label: `${v.toFixed(1)}+ · 影史神作`,
				fill: 'linear-gradient(90deg, #f59e0b, #f43f5e)',
				glow: 'rgba(244, 63, 94, 0.48)',
				textClass: 'text-rose-600 dark:text-rose-400',
				shimmer: false
			};
		return {
			label: '9.5+ · 殿堂臻品 ✦',
			fill: 'linear-gradient(90deg, #f59e0b, #ec4899, #8b5cf6, #38bdf8, #f59e0b)',
			glow: 'rgba(168, 85, 247, 0.55)',
			textClass: 'text-fuchsia-600 dark:text-fuchsia-300',
			shimmer: true
		};
	});

	function commitYearIndex(idx: number) {
		const option = animeYearOptions[idx];
		apply({ year: option?.value ?? '' });
	}

	const activeFilters = $derived(
		(kind === 'anime'
			? [
					tag
						? { key: 'tag', label: animeTags.find((entry) => entry.value === tag)?.label ?? tag }
						: null,
					score ? { key: 'score', label: formatMinRating(parseMinRating(score)) } : null,
					year
						? {
								key: 'year',
								label: animeYearOptions.find((entry) => entry.value === year)?.label ?? ''
							}
						: null
				]
			: [
					genre ? { key: 'genre', label: genre } : null,
					country ? { key: 'country', label: country } : null,
					range !== '0,10' ? { key: 'range', label: formatMinRating(parseMinRating(range)) } : null
				]
		).filter((entry): entry is { key: string; label: string } => entry !== null)
	);

	const rangeLabel = $derived(formatMinRating(parseMinRating(range)));
	const sheetChoices = $derived(
		kind === 'anime'
			? [{ value: '', label: '全部' }, ...animeTags]
			: [
					{ value: '', label: '全部' },
					...(kind === 'tv' ? tvTags : genres).map((item) => ({ value: item, label: item }))
				]
	);

	/** The filter state as a `/browse` query, so a pin is just a link. */
	const query = $derived(
		(kind === 'anime'
			? [
					'type=anime',
					animeSort !== 'heat' ? `sort=${animeSort}` : '',
					tag ? `tag=${encodeURIComponent(tag)}` : '',
					score ? `score=${score}` : '',
					year ? `year=${year}` : ''
				]
			: [
					kind !== 'movie' ? `type=${kind}` : '',
					sort !== 'T' ? `sort=${sort}` : '',
					genre ? `genre=${encodeURIComponent(genre)}` : '',
					country ? `country=${encodeURIComponent(country)}` : '',
					range !== '0,10' ? `range=${encodeURIComponent(range)}` : ''
				]
		)
			.filter(Boolean)
			.join('&')
	);
	const pinLabel = $derived(
		(kind === 'anime'
			? [
					'番剧',
					tag ? (animeTags.find((entry) => entry.value === tag)?.label ?? tag) : '',
					score ? formatMinRating(parseMinRating(score)) : '',
					year ? (animeYearOptions.find((entry) => entry.value === year)?.label ?? '') : ''
				]
			: [kind === 'movie' ? '电影' : '剧集', genre, country, range === '0,10' ? '' : rangeLabel]
		)
			.filter(Boolean)
			.join(' · ')
	);
	const pinned = $derived(pinsStore.items.some((pin) => pin.query === query));

	function readUrlFilters(search: string) {
		const params = new URLSearchParams(search);
		const type = params.get('type');
		const order = params.get('sort');
		const rating = params.get('range');
		const anime = type === 'anime';
		return {
			kind: (anime ? 'anime' : type === 'tv' ? 'tv' : 'movie') as Kind,
			sort: (anime ? 'T' : order === 'R' || order === 'S' ? order : 'T') as Sort,
			genre: (() => {
				const value = params.get('genre') ?? '';
				if (!value || anime) return '';
				return (type === 'tv' ? tvTags.includes(value) : genres.includes(value)) ? value : '';
			})(),
			country: anime ? '' : (params.get('country') ?? ''),
			range: (() => {
				if (anime || !rating) return '0,10';
				const min = parseMinRating(rating);
				return min > 0 ? `${min},10` : '0,10';
			})(),
			animeSort: (anime && BANGUMI_SORTS.some((entry) => entry.value === order)
				? order
				: 'heat') as BangumiSort,
			tag:
				anime && animeTags.some((entry) => entry.value === params.get('tag'))
					? (params.get('tag') ?? '')
					: '',
			score: (() => {
				if (!anime) return '';
				const min = parseMinRating(params.get('score') ?? '');
				return min > 0 ? String(min) : '';
			})(),
			year:
				anime &&
				animeYearOptions.some((entry) => entry.value !== '' && entry.value === params.get('year'))
					? (params.get('year') ?? '')
					: ''
		};
	}

	/* Shallow replace: the URL stays shareable without a navigation cycle. */
	function syncUrl() {
		void goto(query ? resolve(`/browse?${query}`) : resolve('/browse'), {
			shallow: true,
			replace: true
		});
	}

	/* A pin is a query string; applying it just re-parses it as if it were a URL. */
	function applyQuery(pinQuery: string) {
		const next = readUrlFilters(`?${pinQuery}`);
		kind = next.kind;
		sort = next.sort;
		genre = next.genre;
		country = next.country;
		range = next.range;
		animeSort = next.animeSort;
		tag = next.tag;
		score = next.score;
		year = next.year;
		syncUrl();
		load(true);
	}

	async function togglePin() {
		const existing = pinsStore.items.find((pin) => pin.query === query);
		if (existing) {
			await pinsStore.remove(existing.id);
			toast.success('已取消固定');
			return;
		}
		await pinsStore.add({ label: pinLabel, query });
		toast.success('已固定到边栏');
	}

	$effect(() => {
		const dialog = filterDialog;
		if (!dialog) return;
		const cleanup = enableLightDismissFallback(dialog);
		return cleanup;
	});

	$effect(() => {
		const dialog = filterDialog;
		if (!dialog) return;
		if (filtersOpen) {
			showDialog(dialog);
			dialog.querySelector<HTMLElement>('[data-panel]')?.focus({ preventScroll: true });
		} else {
			hideDialog(dialog);
		}
	});

	/** Resolves true when fresh rows landed, false when the request failed or was
	 *  superseded — the refresh button reports the difference, so it cannot claim
	 *  success for a request that never arrived. */
	async function load(reset: boolean, refresh = false): Promise<boolean> {
		/* The anime segment runs on Kazumi rules, not the Douban directory. */
		if (kind === 'anime') return false;
		const current = ++token;
		if (reset) {
			/* A refresh keeps the rows on screen: no skeleton, no empty state. */
			loading = !refresh;
			failed = false;
		} else {
			loadingMore = true;
		}

		const start = reset ? 0 : offset;

		try {
			const next =
				kind === 'tv'
					? await searchSubjects({
							type: 'tv',
							tag: genre || '热门',
							sort: sortToSubjectSort[sort],
							page_limit: PAGE_SIZE,
							page_start: start,
							refresh
						})
					: await searchDouban({
							sort,
							range,
							genres: genre || undefined,
							countries: country || undefined,
							type: kind,
							start,
							refresh
						});
			if (current !== token) return false;
			offset = reset ? next.length : offset + next.length;
			const seen = new Set(reset ? [] : items.map((item) => item.id));
			const fresh = next.filter((item) => item.cover && !seen.has(item.id));
			items = reset ? fresh : [...items, ...fresh];
			failed = reset && fresh.length === 0;
			/* Douban pages are fixed size: an empty page means the end. */
			hasMore = next.length > 0 && fresh.length > 0;
			return !failed;
		} catch (error) {
			console.error('[Browse] Failed to load subjects:', error);
			if (current !== token) return false;
			if (refresh) {
				/* Keep what is on screen: a failed refresh is not an empty catalogue. */
				if (items.length > 0) toast.error('刷新失败，仍显示已有内容');
				else failed = true;
			} else if (reset) {
				failed = true;
			}
			return false;
		} finally {
			if (current === token) {
				loading = false;
				loadingMore = false;
			}
		}
	}

	/**
	 * The header's 刷新: re-request the first page and drop the stale cache entry.
	 * 番剧 asks its own grid, because that grid pages itself; the callback keeps
	 * the button honest while the request is in the air.
	 */
	async function refresh() {
		if (refreshing) return;
		if (kind === 'anime') {
			animeRefresh += 1;
			return;
		}
		refreshing = true;
		try {
			if (await load(true, true)) toast.success('已刷新');
		} finally {
			refreshing = false;
		}
	}

	/* URL is the source of truth: a sidebar pin lands here and sets the filters. */
	let started = false;
	$effect(() => {
		const search = page.url.search;
		untrack(() => {
			const next = readUrlFilters(search);
			const changed =
				next.kind !== kind ||
				next.sort !== sort ||
				next.genre !== genre ||
				next.country !== country ||
				next.range !== range ||
				next.animeSort !== animeSort ||
				next.tag !== tag ||
				next.score !== score ||
				next.year !== year;
			if (changed) {
				kind = next.kind;
				sort = next.sort;
				genre = next.genre;
				country = next.country;
				range = next.range;
				animeSort = next.animeSort;
				tag = next.tag;
				score = next.score;
				year = next.year;
			}
			if (!started) {
				started = true;
				if (kind !== 'anime') load(true);
				return;
			}
			if (changed && kind !== 'anime') load(true);
		});
	});

	/*
	/*
	 * Return to top: the shell's `<main>` is the scroll container, so the
	 * document's `scrollY` stays at 0 and the button has to watch the element.
	 * Both grids live under it, so 番剧 gets the same control.
	 */
	$effect(() => {
		const el = pageEl?.closest('main');
		if (!el) return;
		const onScroll = () => {
			showScrollTop = el.scrollTop > el.clientHeight * 1.25;
		};
		onScroll();
		el.addEventListener('scroll', onScroll, { passive: true });
		return () => el.removeEventListener('scroll', onScroll);
	});

	function scrollToTop() {
		const el = pageEl?.closest('main');
		if (!el) return;
		const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
		el.scrollTo({ top: 0, behavior: reduce ? 'auto' : 'smooth' });
	}

	function apply(
		next: Partial<{
			kind: Kind;
			sort: Sort;
			genre: string;
			country: string;
			range: string;
			animeSort: BangumiSort;
			tag: string;
			score: string;
			year: string;
		}>
	) {
		if (next.kind !== undefined && next.kind !== kind) {
			kind = next.kind;
			genre = '';
			country = '';
			range = '0,10';
			tag = '';
			score = '';
			year = '';
			animeSort = 'heat';
		}
		if (next.sort !== undefined) sort = next.sort;
		if (next.genre !== undefined) genre = next.genre;
		if (next.country !== undefined) country = next.country;
		if (next.range !== undefined) range = next.range;
		if (next.animeSort !== undefined) animeSort = next.animeSort;
		if (next.tag !== undefined) tag = next.tag;
		if (next.score !== undefined) score = next.score;
		if (next.year !== undefined) year = next.year;
		syncUrl();
		/* Douban only: 番剧 pages itself from its props. */
		if (kind !== 'anime') load(true);
	}

	function clearFilter(key: string) {
		if (key === 'genre') apply({ genre: '' });
		else if (key === 'country') apply({ country: '' });
		else if (key === 'range') apply({ range: '0,10' });
		else if (key === 'tag') apply({ tag: '' });
		else if (key === 'score') apply({ score: '' });
		else apply({ year: '' });
	}

	function resetFilters() {
		if (kind === 'anime') apply({ tag: '', score: '', year: '' });
		else apply({ genre: '', country: '', range: '0,10' });
	}

	function openSubject(subject: DoubanSubject) {
		selected = subject;
		overlayOpen = true;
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

	function creditFor(subject: DoubanSubject): string {
		if (subject.director?.length) return `导演 ${subject.director.slice(0, 2).join(' / ')}`;
		if (subject.actors?.length) return `主演 ${subject.actors.slice(0, 2).join(' / ')}`;
		return '';
	}
</script>

<div bind:this={pageEl} class="mx-auto w-full max-w-[96rem] px-(--page-x) pt-4 pb-12">
	<header class="mb-4 flex items-end justify-between gap-3">
		<div class="min-w-0">
			<h1 class="text-title-1 text-label">浏览</h1>
			<p class="mt-0.5 text-[11px] text-label-3">
				{kind === 'movie'
					? '翻阅豆瓣电影目录'
					: kind === 'tv'
						? '翻阅豆瓣剧集目录'
						: '翻阅 Bangumi 番剧'}
			</p>
		</div>
		<div class="flex shrink-0 items-center gap-2">
			<SegmentedControl
				options={typeOptions}
				value={kind}
				onchange={(value) => apply({ kind: value })}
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
					class="pointer-coarse:size-[18px] {refreshing ? 'animate-spin' : ''}"
					aria-hidden="true"
				/>
			</button>
		</div>
	</header>

	<!-- Unified Liquid Glass filter toolbar -->
	<div class="mb-3 flex flex-wrap items-center justify-between gap-2">
		{#if kind === 'anime'}
			<SegmentedControl
				options={BANGUMI_SORTS}
				value={animeSort}
				onchange={(value) => apply({ animeSort: value })}
				label="排序方式"
			/>
		{:else}
			<SegmentedControl
				options={sortOptions}
				value={sort}
				onchange={(value) => apply({ sort: value })}
				label="排序方式"
			/>
		{/if}

		<div class="flex items-center gap-2">
			<button
				type="button"
				onclick={() => (filtersOpen = true)}
				class="press glass inline-flex h-8 items-center gap-1.5 rounded-full px-3.5 text-subhead font-medium transition-colors pointer-coarse:h-11 {activeFilters.length >
				0
					? 'bg-accent-soft text-accent-text'
					: 'text-label-2 hover:text-label'}"
				aria-haspopup="dialog"
			>
				<FunnelSimple size={14} weight="bold" aria-hidden="true" />
				<span>筛选</span>
				{#if activeFilters.length > 0}
					<span
						class="tnum rounded-full bg-accent px-1.5 py-px text-caption-2 font-semibold text-accent-label"
					>
						{activeFilters.length}
					</span>
				{/if}
			</button>

			{#if hasSidebar}
				<button
					type="button"
					onclick={togglePin}
					aria-pressed={pinned}
					title={pinned ? '从边栏移除这组筛选' : '固定到边栏'}
					class="press glass inline-flex h-8 items-center gap-1.5 rounded-full px-3 text-subhead font-medium transition-colors pointer-coarse:h-11 {pinned
						? 'bg-accent-soft text-accent-text'
						: 'text-label-2 hover:text-label'}"
				>
					<PushPin size={14} weight={pinned ? 'fill' : 'regular'} aria-hidden="true" />
					<span>{pinned ? '已固定' : '固定到边栏'}</span>
				</button>
			{/if}
		</div>
	</div>

	{#if activeFilters.length > 0}
		<div class="mb-3 flex flex-wrap items-center gap-1.5">
			{#each activeFilters as filter (filter.key)}
				<button
					type="button"
					onclick={() => clearFilter(filter.key)}
					class="press inline-flex h-7 items-center gap-1 rounded-full bg-fill-2 pr-2 pl-3 text-footnote font-medium text-label pointer-coarse:h-9"
					aria-label={`移除筛选 ${filter.label}`}
				>
					{filter.label}
					<X size={11} weight="bold" aria-hidden="true" />
				</button>
			{/each}
			<button
				type="button"
				onclick={resetFilters}
				class="press h-7 rounded-full px-2.5 text-footnote font-medium text-label-3 hover:text-label pointer-coarse:h-9"
			>
				重置
			</button>
		</div>
	{/if}

	{#if kind === 'anime'}
		<AnimeDiscover
			sort={animeSort}
			{tag}
			{score}
			{year}
			onReset={resetFilters}
			refreshToken={animeRefresh}
			onBusy={(busy) => (refreshing = busy)}
		/>
	{:else if failed}
		<EmptyState
			icon={Compass}
			title="取不到豆瓣目录"
			description="换个筛选条件，或检查网络后重试。"
		>
			{#snippet action()}
				<button
					type="button"
					onclick={() => load(true)}
					class="press h-9 rounded-control bg-accent px-4 text-subhead font-medium text-accent-label pointer-coarse:h-11"
				>
					重新载入
				</button>
			{/snippet}
		</EmptyState>
	{:else}
		<PosterGrid
			{items}
			{loading}
			{loadingMore}
			{hasMore}
			moreFailed={false}
			onLoadMore={() => void load(false)}
		>
			{#snippet card(subject)}
				<PosterCard
					title={subject.title}
					art={subject.cover}
					rating={subject.rate}
					meta={kind === 'movie' ? '电影' : '剧集'}
					sub={creditFor(subject)}
					contextItems={menuFor(subject)}
					onclick={() => openSubject(subject)}
				/>
			{/snippet}
		</PosterGrid>
	{/if}

	<button
		type="button"
		onclick={scrollToTop}
		aria-label="回到顶部"
		title="回到顶部"
		data-visible={showScrollTop}
		inert={!showScrollTop}
		class="scroll-top press glass grid size-11 place-items-center rounded-full text-label-2 hover:text-label"
	>
		<ArrowUp size={17} weight="bold" aria-hidden="true" />
	</button>
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />

<dialog
	bind:this={filterDialog}
	data-sheet="bottom"
	closedby="any"
	aria-label="筛选"
	onclose={() => (filtersOpen = false)}
	class="m-0 mt-auto max-h-[calc(var(--app-h)*0.86)] w-full max-w-none sm:m-auto sm:w-[min(34rem,calc(var(--app-w)-2rem))]"
>
	<div
		data-panel
		tabindex="-1"
		class="filter-glass flex max-h-[calc(var(--app-h)*0.86)] flex-col overflow-hidden rounded-t-[24px] text-label focus-visible:outline-none sm:max-h-[min(40rem,calc(var(--app-h)-3rem))] sm:rounded-[20px]"
	>
		<!-- Mobile sheet handle -->
		<div class="flex justify-center pt-2.5 sm:hidden" aria-hidden="true">
			<span class="h-1 w-9 rounded-full bg-label-4"></span>
		</div>

		<header class="flex items-center justify-between gap-3 px-5 pt-3.5 pb-3 sm:pt-4">
			<h2 class="text-title-3 text-label">筛选条件</h2>
			<div class="flex items-center gap-2">
				<button
					type="button"
					onclick={resetFilters}
					class="press h-8 rounded-full px-3 text-subhead font-medium text-label-2 hover:bg-fill hover:text-label pointer-coarse:h-11 pointer-coarse:px-4"
				>
					重置
				</button>
				<button
					type="button"
					onclick={() => (filtersOpen = false)}
					class="press h-8 rounded-full bg-accent px-4 text-subhead font-semibold text-accent-label pointer-coarse:h-11 pointer-coarse:px-5"
				>
					完成
				</button>
			</div>
		</header>

		<div
			class="custom-scroll min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 pt-1 pb-[max(1.25rem,var(--safe-bottom))]"
		>
			{#if hasSidebar && pinsStore.items.length > 0}
				<fieldset class="mb-5">
					<legend class="mb-2 text-footnote font-semibold text-label-2">已固定筛选</legend>
					<div class="flex flex-wrap gap-1.5">
						{#each pinsStore.items as pin (pin.id)}
							{@const isActivePin = query === pin.query}
							<span
								class="inline-flex h-9 items-center rounded-full pr-1 pl-3 text-subhead font-medium transition-colors {isActivePin
									? 'bg-accent-soft text-accent-text'
									: 'bg-fill-2 text-label'}"
							>
								<button
									type="button"
									aria-current={isActivePin ? 'true' : undefined}
									onclick={() => applyQuery(pin.query)}
									class="inline-flex max-w-[12rem] items-center gap-1.5 pr-1 text-left"
								>
									<PushPin
										size={12}
										weight={isActivePin ? 'fill' : 'regular'}
										class="shrink-0"
										aria-hidden="true"
									/>
									<span class="truncate">{pin.label}</span>
								</button>
								<button
									type="button"
									onclick={() => pinsStore.remove(pin.id)}
									aria-label={`取消固定 ${pin.label}`}
									class="press grid size-7 place-items-center rounded-full text-label-3 hover:bg-fill-3 hover:text-label"
								>
									<X size={11} weight="bold" aria-hidden="true" />
								</button>
							</span>
						{/each}
					</div>
				</fieldset>
			{/if}

			<fieldset class="mb-5">
				<legend class="mb-2 text-caption font-medium text-label-2">
					{kind === 'tv' ? '剧集分类' : kind === 'anime' ? '标签' : '类型'}
				</legend>
				<div class="flex flex-wrap gap-1.5 pointer-coarse:gap-y-3">
					{#each sheetChoices as item (item.value)}
						<Chip
							size="md"
							selected={kind === 'anime' ? tag === item.value : genre === item.value}
							onclick={() =>
								kind === 'anime' ? apply({ tag: item.value }) : apply({ genre: item.value })}
						>
							{item.label}
						</Chip>
					{/each}
				</div>
			</fieldset>

			{#if kind === 'movie'}
				<fieldset class="mb-5">
					<legend class="mb-2 text-caption font-medium text-label-2">地区</legend>
					<div class="flex flex-wrap gap-1.5 pointer-coarse:gap-y-3">
						<Chip size="md" selected={country === ''} onclick={() => apply({ country: '' })}>
							全部
						</Chip>
						{#each countries as item (item)}
							<Chip size="md" selected={country === item} onclick={() => apply({ country: item })}>
								{item}
							</Chip>
						{/each}
					</div>
				</fieldset>

				{@render ratingSlider('browse-rating-slider')}
			{:else if kind === 'anime'}
				<div class="mb-5">
					{@render ratingSlider('anime-rating-slider')}
				</div>

				<fieldset>
					<div class="mb-2 flex items-center justify-between gap-2">
						<label for="anime-year-slider" class="text-footnote font-semibold text-label-2">
							放送年份
						</label>
						<span
							class="tnum text-subhead font-semibold {draftYearIndex > 0
								? 'text-accent-text'
								: 'text-label-3'}"
						>
							{animeYearOptions[draftYearIndex]?.label ?? '全部年份'}
						</span>
					</div>
					<div class="rounded-[16px] border border-sep/70 bg-fill/70 px-3.5 py-3">
						<div class="capsule-slider-wrap">
							<div class="capsule-track" aria-hidden="true">
								<div
									class="capsule-fill"
									style="width: calc(28px + (100% - 28px) * {draftYearIndex /
										(animeYearOptions.length - 1)}); background: {draftYearIndex > 0
										? 'var(--accent)'
										: 'var(--fill-3)'};"
								></div>
								<div class="capsule-dots">
									{#each [0, 1, 2, 3, 4] as dot (dot)}
										<span class="capsule-dot"></span>
									{/each}
								</div>
							</div>
							<input
								id="anime-year-slider"
								type="range"
								min="0"
								max={animeYearOptions.length - 1}
								step="1"
								value={draftYearIndex}
								oninput={(event) => (draftYearIndex = Number(event.currentTarget.value))}
								onchange={(event) => commitYearIndex(Number(event.currentTarget.value))}
								class="capsule-input"
							/>
						</div>
						<div
							class="tnum mt-2 flex justify-between px-1 text-caption-2 text-label-3"
							aria-hidden="true"
						>
							<span>不限</span>
							<span>{animeYearOptions[2].value}</span>
							<span>{animeYearOptions[4].value}</span>
							<span>{animeYearOptions[6].value}</span>
							<span>{animeYearOptions[8].value}</span>
						</div>
					</div>
				</fieldset>
			{/if}

			{#if hasSidebar}
				<button
					type="button"
					onclick={togglePin}
					aria-pressed={pinned}
					class="press mt-6 inline-flex h-10 w-full items-center justify-center gap-1.5 rounded-full border text-subhead font-medium transition-colors pointer-coarse:h-11 {pinned
						? 'border-transparent bg-accent-soft text-accent-text'
						: 'border-sep bg-fill/60 text-label-2 hover:text-label'}"
				>
					<PushPin size={14} weight={pinned ? 'fill' : 'regular'} aria-hidden="true" />
					{pinned ? '已固定到边栏' : '固定到边栏'}
				</button>
			{/if}
		</div>
	</div>
</dialog>

{#snippet ratingSlider(id: string)}
	<fieldset>
		<div class="mb-2 flex items-center justify-between gap-2">
			<label for={id} class="text-footnote font-semibold text-label-2">最低评分</label>
			<span class="tnum text-subhead font-semibold transition-colors {ratingTier.textClass}">
				{ratingTier.label}
			</span>
		</div>
		<div
			class="rounded-[16px] border border-sep/70 bg-fill/70 px-3.5 py-3 transition-shadow duration-(--dur-3)"
			style="box-shadow: 0 0 24px -8px {ratingTier.glow};"
		>
			<div class="capsule-slider-wrap">
				<div class="capsule-track" aria-hidden="true">
					<div
						class="capsule-fill {ratingTier.shimmer ? 'capsule-shimmer' : ''}"
						style="width: calc(28px + (100% - 28px) * {draftRatingIndex /
							(RATING_STOPS.length -
								1)}); background: {ratingTier.fill}; box-shadow: 0 0 16px -2px {ratingTier.glow};"
					></div>
					<div class="capsule-dots">
						{#each [0, 1, 2, 3, 4] as dot (dot)}
							<span class="capsule-dot"></span>
						{/each}
					</div>
				</div>
				<input
					{id}
					type="range"
					min="0"
					max={RATING_STOPS.length - 1}
					step="1"
					value={draftRatingIndex}
					oninput={(event) => (draftRatingIndex = Number(event.currentTarget.value))}
					onchange={(event) => commitRatingIndex(Number(event.currentTarget.value))}
					class="capsule-input"
				/>
			</div>
			<div
				class="tnum mt-2 flex justify-between px-1 text-caption-2 text-label-3"
				aria-hidden="true"
			>
				<span>不限</span>
				<span>6.5</span>
				<span>7.5</span>
				<span>8.5</span>
				<span>9.5</span>
			</div>
		</div>
	</fieldset>
{/snippet}

<style>
	.filter-glass {
		background-color: var(--glass);
		-webkit-backdrop-filter: blur(36px) saturate(195%);
		backdrop-filter: blur(36px) saturate(195%);
		box-shadow:
			inset 0 1px 0 var(--glass-highlight),
			0 0 0 1px var(--glass-line),
			var(--elevation-float);
	}

	:global([data-perf='low']) .filter-glass {
		background-color: var(--bg-elev);
		-webkit-backdrop-filter: none;
		backdrop-filter: none;
	}

	.capsule-slider-wrap {
		position: relative;
		height: 28px;
		display: flex;
		align-items: center;
	}

	.capsule-track {
		position: relative;
		width: 100%;
		height: 28px;
		border-radius: 999px;
		overflow: hidden;
		background-color: var(--fill-2);
		box-shadow: inset 0 1px 2px rgba(0, 0, 0, 0.2);
	}

	.capsule-fill {
		position: absolute;
		inset: 0 auto 0 0;
		border-radius: 999px;
		transition:
			background var(--dur-3) var(--ease-out),
			box-shadow var(--dur-3) var(--ease-out);
	}

	.capsule-shimmer {
		background-size: 220% 100% !important;
	}

	@media (prefers-reduced-motion: no-preference) {
		.capsule-shimmer {
			animation: rating-shimmer 2.8s linear infinite;
		}

		@keyframes rating-shimmer {
			from {
				background-position: 0% 50%;
			}
			to {
				background-position: 220% 50%;
			}
		}
	}

	.capsule-dots {
		position: absolute;
		inset: 0 12px;
		display: flex;
		align-items: center;
		justify-content: space-between;
		pointer-events: none;
	}

	.capsule-dot {
		width: 4px;
		height: 4px;
		border-radius: 999px;
		background-color: rgba(255, 255, 255, 0.42);
	}

	.capsule-input {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		margin: 0;
		-webkit-appearance: none;
		appearance: none;
		background: transparent;
		cursor: pointer;
	}

	.capsule-input:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 3px;
		border-radius: 999px;
	}

	.capsule-input::-webkit-slider-thumb {
		-webkit-appearance: none;
		appearance: none;
		width: 24px;
		height: 24px;
		margin: 2px;
		border-radius: 999px;
		background: #ffffff;
		box-shadow:
			0 1px 4px rgba(0, 0, 0, 0.35),
			0 0 0 0.5px rgba(0, 0, 0, 0.08);
		transition: transform var(--dur-1) var(--ease-out);
	}

	@media (hover: hover) {
		.capsule-input:hover::-webkit-slider-thumb {
			transform: scale(1.06);
		}
	}

	.capsule-input:active::-webkit-slider-thumb {
		transform: scale(0.95);
	}

	.capsule-input::-moz-range-thumb {
		width: 24px;
		height: 24px;
		border: 0;
		border-radius: 999px;
		background: #ffffff;
		box-shadow:
			0 1px 4px rgba(0, 0, 0, 0.35),
			0 0 0 0.5px rgba(0, 0, 0, 0.08);
		transition: transform var(--dur-1) var(--ease-out);
	}

	@media (pointer: coarse) {
		.capsule-slider-wrap,
		.capsule-track {
			height: 34px;
		}
		.capsule-input::-webkit-slider-thumb {
			width: 30px;
			height: 30px;
		}
		.capsule-input::-moz-range-thumb {
			width: 30px;
			height: 30px;
		}
	}
</style>
