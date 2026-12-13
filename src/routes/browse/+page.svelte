<script lang="ts">
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { ArrowUp, Compass, Play, Heart, Copy, FunnelSimple, X, PushPin } from 'phosphor-svelte';
	import { searchDouban, searchSubjects, type DoubanSubject } from '#lib/api/douban';
	import { DOUBAN_CHART_GENRE_IDS } from '#lib/api/constants';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Chip from '#lib/ui/Chip.svelte';
	import Select from '#lib/ui/Select.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import AnimeDiscover from '#lib/mods/anime/AnimeDiscover.svelte';
	import { favouritesStore } from '#lib/stores/favourites.svelte';
	import { pinsStore } from '#lib/stores/pins.svelte';
	import { shellStore } from '#lib/stores/shell.svelte';
	import { toast } from 'svelte-sonner';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import type { MenuItem } from '#lib/ui/menu-types';

	type Kind = 'movie' | 'tv' | 'anime';
	type Sort = 'T' | 'R' | 'S';

	/* Rows per request, and how far below the view a page starts loading. */
	const PAGE_SIZE = 24;
	const PRELOAD_DISTANCE = 900;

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
	const ranges = [
		{ value: '0,10', label: '全部评分' },
		{ value: '9,10', label: '9 分以上' },
		{ value: '8,10', label: '8 分以上' },
		{ value: '7,10', label: '7 分以上' }
	];

	let kind = $state<Kind>('movie');
	let sort = $state<Sort>('T');
	let genre = $state('');
	let country = $state('');
	let range = $state('0,10');

	let items = $state<DoubanSubject[]>([]);
	let loading = $state(true);
	let loadingMore = $state(false);
	let failed = $state(false);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);

	let token = 0;
	let hasMore = $state(true);
	/* Raw rows already asked for. Cards are filtered (no cover, duplicates), so
	   the grid length is *not* a valid page offset: Douban would replay rows and
	   the run would end early on a page of nothing but duplicates. */
	let offset = 0;
	/* The sentinel sits inside the preload band around the scroll view. */
	let atEnd = $state(false);
	/* The floating return-to-top control, once the grid is a screen and a half down. */
	let showScrollTop = $state(false);
	let sentinel = $state<HTMLDivElement | null>(null);
	let gridEl = $state<HTMLDivElement | null>(null);
	let columns = $state(3);

	/* Touch filtering: the three selects are unusable on a phone, so compact
	   widths get one button opening a chip sheet instead. */
	let filtersOpen = $state(false);
	let filterDialog = $state<HTMLDialogElement | null>(null);

	/* Pinning saves a query into the sidebar. A tablet's icon rail has no sidebar,
	   so the control would promise a place the viewer can never open. */
	const hasSidebar = $derived(shellStore.mode === 'sidebar');
	const activeFilters = $derived(
		[
			genre ? { key: 'genre', label: genre } : null,
			country ? { key: 'country', label: country } : null,
			range !== '0,10'
				? { key: 'range', label: ranges.find((r) => r.value === range)?.label ?? '' }
				: null
		].filter((entry): entry is { key: string; label: string } => entry !== null)
	);

	/* Fill the open cells of the current row, then one whole row. */
	const skeletonCount = $derived(((columns - (items.length % columns)) % columns) + columns);

	const rangeLabel = $derived(ranges.find((entry) => entry.value === range)?.label ?? '');
	/* TV has categories instead of genres, and no country/score filters. */
	const genreOptions = $derived(
		kind === 'tv'
			? [{ value: '', label: '全部剧集' }, ...tvTags.map((tag) => ({ value: tag, label: tag }))]
			: [{ value: '', label: '全部类型' }, ...genres.map((item) => ({ value: item, label: item }))]
	);
	const genreChoices = $derived(kind === 'tv' ? tvTags : genres);

	/** The filter state as a `/browse` query, so a pin is just a link. */
	const query = $derived(
		[
			kind !== 'movie' ? `type=${kind}` : '',
			sort !== 'T' ? `sort=${sort}` : '',
			genre ? `genre=${encodeURIComponent(genre)}` : '',
			country ? `country=${encodeURIComponent(country)}` : '',
			range !== '0,10' ? `range=${encodeURIComponent(range)}` : ''
		]
			.filter(Boolean)
			.join('&')
	);
	const pinLabel = $derived(
		[kind === 'movie' ? '电影' : '剧集', genre, country, range === '0,10' ? '' : rangeLabel]
			.filter(Boolean)
			.join(' · ')
	);
	const pinned = $derived(pinsStore.items.some((pin) => pin.query === query));

	function readUrlFilters(search: string) {
		const params = new URLSearchParams(search);
		const type = params.get('type');
		const order = params.get('sort');
		const score = params.get('range');
		return {
			kind: (type === 'anime' ? 'anime' : type === 'tv' ? 'tv' : 'movie') as Kind,
			sort: (order === 'R' || order === 'S' ? order : 'T') as Sort,
			genre: (() => {
				const value = params.get('genre') ?? '';
				if (!value || type === 'anime') return '';
				return (type === 'tv' ? tvTags.includes(value) : genres.includes(value)) ? value : '';
			})(),
			country: type === 'anime' ? '' : (params.get('country') ?? ''),
			range:
				type !== 'anime' && ranges.some((entry) => entry.value === score)
					? (score as string)
					: '0,10'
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

	$effect(() => {
		const dialog = filterDialog;
		if (!dialog) return;
		const cleanup = enableLightDismissFallback(dialog);
		return cleanup;
	});

	$effect(() => {
		const dialog = filterDialog;
		if (!dialog) return;
		if (filtersOpen) showDialog(dialog);
		else hideDialog(dialog);
	});

	async function load(reset: boolean) {
		/* The anime segment runs on Kazumi rules, not the Douban directory. */
		if (kind === 'anime') return;
		const current = ++token;
		if (reset) {
			loading = true;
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
							page_start: start
						})
					: await searchDouban({
							sort,
							range,
							genres: genre || undefined,
							countries: country || undefined,
							type: kind,
							start
						});
			if (current !== token) return;
			offset = reset ? next.length : offset + next.length;
			const seen = new Set(reset ? [] : items.map((item) => item.id));
			const fresh = next.filter((item) => item.cover && !seen.has(item.id));
			items = reset ? fresh : [...items, ...fresh];
			failed = reset && fresh.length === 0;
			/* Douban pages are fixed size: an empty page means the end. */
			hasMore = next.length > 0 && fresh.length > 0;
		} catch (error) {
			console.error('[Browse] Failed to load subjects:', error);
			if (current === token && reset) failed = true;
		} finally {
			if (current === token) {
				loading = false;
				loadingMore = false;
			}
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
				next.range !== range;
			if (changed) {
				kind = next.kind;
				sort = next.sort;
				genre = next.genre;
				country = next.country;
				range = next.range;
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
	 * Infinite scroll: the sentinel below the grid pulls the next page.
	 *
	 * The page scrolls inside the shell's `<main>`, not the document, so the
	 * observer is rooted there. Rooted at the viewport instead, that container's
	 * clip ate the whole preload margin and the sentinel only ever fired on its
	 * last visible pixel. The verdict is kept in state so the effect below can
	 * pull again when the page grows while the sentinel stays in range — no new
	 * intersection change would fire, and a short first page would stall for good.
	 */
	$effect(() => {
		if (kind === 'anime') {
			atEnd = false;
			return;
		}
		const el = sentinel;
		if (!el) return;
		const root = el.closest('main');
		const observer = new IntersectionObserver(
			(entries) => {
				atEnd = Boolean(entries[0]?.isIntersecting);
			},
			{ root, rootMargin: `${PRELOAD_DISTANCE}px 0px` }
		);
		atEnd = false;
		observer.observe(el);
		return () => observer.disconnect();
	});

	$effect(() => {
		if (kind === 'anime' || !atEnd || loading || loadingMore || failed || !hasMore) return;
		void load(false);
	});

	/*
	 * Return to top: the shell's `<main>` is the scroll container, so the
	 * document's `scrollY` stays at 0 and the button has to watch the element.
	 */
	$effect(() => {
		if (kind === 'anime') {
			showScrollTop = false;
			return;
		}
		const el = (gridEl ?? sentinel)?.closest('main');
		if (!el) return;
		const onScroll = () => {
			showScrollTop = el.scrollTop > el.clientHeight * 1.25;
		};
		onScroll();
		el.addEventListener('scroll', onScroll, { passive: true });
		return () => el.removeEventListener('scroll', onScroll);
	});

	function scrollToTop() {
		const el = (gridEl ?? sentinel)?.closest('main');
		if (!el) return;
		const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
		el.scrollTo({ top: 0, behavior: reduce ? 'auto' : 'smooth' });
	}

	function apply(
		next: Partial<{ kind: Kind; sort: Sort; genre: string; country: string; range: string }>
	) {
		if (next.kind !== undefined && next.kind !== kind) {
			kind = next.kind;
			genre = '';
			country = '';
			range = '0,10';
		}
		if (next.sort !== undefined) sort = next.sort;
		if (next.genre !== undefined) genre = next.genre;
		if (next.country !== undefined) country = next.country;
		if (next.range !== undefined) range = next.range;
		syncUrl();
		/* Douban only: the anime segment owns its own search. */
		if (kind !== 'anime') load(true);
	}

	function clearFilter(key: string) {
		if (key === 'genre') apply({ genre: '' });
		else if (key === 'country') apply({ country: '' });
		else apply({ range: '0,10' });
	}

	function resetFilters() {
		apply({ genre: '', country: '', range: '0,10' });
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

	function menuFor(subject: DoubanSubject): MenuItem[] {
		return [
			{ id: 'sources', label: '查看片源', icon: Play, onSelect: () => openSubject(subject) },
			{
				id: 'favourite',
				label: favouritesStore.has(subject.id, 'douban') ? '取消收藏' : '加入收藏',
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

	function creditFor(subject: DoubanSubject): string {
		if (subject.director?.length) return `导演 ${subject.director.slice(0, 2).join(' / ')}`;
		if (subject.actors?.length) return `主演 ${subject.actors.slice(0, 2).join(' / ')}`;
		return '';
	}
</script>

<div class="mx-auto w-full max-w-[96rem] px-(--page-x) pt-4 pb-12">
	<header class="mb-4 flex flex-wrap items-end justify-between gap-3">
		<div>
			<h1 class="text-title-1 text-label">浏览</h1>
			<p class="mt-0.5 text-[11px] text-label-3">
				{kind === 'movie'
					? '按类型、地区与评分翻阅豆瓣目录'
					: kind === 'tv'
						? '按剧集分类翻阅豆瓣剧集'
						: '按标签、评分与年份翻阅 Bangumi 番剧'}
			</p>
		</div>
		<SegmentedControl
			options={typeOptions}
			value={kind}
			onchange={(value) => apply({ kind: value })}
			label="内容类型"
		/>
	</header>

	<!-- Douban's sort, genre, region and score do not exist for the anime segment. -->
	{#if kind !== 'anime'}
		<div class="mb-3 flex flex-wrap items-center gap-1.5">
			{#each sortOptions as option (option.value)}
				<Chip selected={sort === option.value} onclick={() => apply({ sort: option.value })}>
					{option.label}
				</Chip>
			{/each}

			<span class="mx-1 hidden h-4 w-px bg-sep lg:block" aria-hidden="true"></span>

			<div class="hidden items-center gap-1.5 lg:flex">
				<Select
					bind:value={genre}
					onchange={() => apply({ genre })}
					label="类型"
					options={genreOptions}
				/>

				{#if kind === 'movie'}
					<Select
						bind:value={country}
						onchange={() => apply({ country })}
						label="地区"
						options={[
							{ value: '', label: '全部地区' },
							...countries.map((item) => ({ value: item, label: item }))
						]}
					/>

					<Select
						bind:value={range}
						onchange={() => apply({ range })}
						label="评分"
						options={ranges}
					/>
				{/if}
			</div>

			{#if hasSidebar}
				<button
					type="button"
					onclick={togglePin}
					aria-pressed={pinned}
					title={pinned ? '从边栏移除这组筛选' : '把这组筛选固定到边栏'}
					class="press hidden h-8 items-center gap-1.5 rounded-full border px-3 text-[12px] font-medium transition-colors lg:inline-flex {pinned
						? 'border-transparent bg-accent-soft text-accent-text'
						: 'border-sep bg-fill/60 text-label-2 hover:text-label'}"
				>
					<PushPin size={14} weight={pinned ? 'fill' : 'regular'} aria-hidden="true" />
					{pinned ? '已固定' : '固定到边栏'}
				</button>
			{/if}

			<button
				type="button"
				onclick={() => (filtersOpen = true)}
				class="press ml-auto inline-flex h-8 items-center gap-1.5 rounded-full border border-sep bg-fill/60 px-3 text-[12px] font-medium transition-colors lg:hidden {activeFilters.length >
				0
					? 'border-transparent bg-accent-soft text-accent-text'
					: 'text-label-2'}"
				aria-haspopup="dialog"
			>
				<FunnelSimple size={14} weight="bold" aria-hidden="true" />
				筛选
				{#if activeFilters.length > 0}
					<span
						class="tnum rounded-full bg-accent px-1.5 text-[10px] font-semibold text-accent-label"
					>
						{activeFilters.length}
					</span>
				{/if}
			</button>
		</div>

		{#if activeFilters.length > 0}
			<div class="mb-3 flex flex-wrap items-center gap-1.5">
				{#each activeFilters as filter (filter.key)}
					<button
						type="button"
						onclick={() => clearFilter(filter.key)}
						class="press inline-flex h-7 items-center gap-1 rounded-full bg-fill-2 pr-1.5 pl-2.5 text-[11px] font-medium text-label"
						aria-label={`移除筛选 ${filter.label}`}
					>
						{filter.label}
						<X size={11} weight="bold" aria-hidden="true" />
					</button>
				{/each}
				<button
					type="button"
					onclick={resetFilters}
					class="press h-7 rounded-full px-2 text-[11px] font-medium text-label-3 hover:text-label"
				>
					清除全部
				</button>
			</div>
		{/if}
	{/if}

	{#if kind === 'anime'}
		<AnimeDiscover />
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
					class="press h-[26px] rounded-[5px] bg-accent px-3 text-[12px] font-medium text-accent-label"
				>
					重新载入
				</button>
			{/snippet}
		</EmptyState>
	{:else}
		<!-- Three across a phone, then one more per breakpoint: never a wall of tiny posters. -->
		<div
			bind:this={gridEl}
			class="grid grid-cols-3 gap-x-3 gap-y-5 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7"
			aria-busy={loading || loadingMore}
		>
			{#if loading}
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
						rating={subject.rate}
						meta={kind === 'movie' ? '电影' : '剧集'}
						sub={creditFor(subject)}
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

		{#if !loading && !loadingMore && !hasMore && items.length > 0}
			<p class="py-6 text-center text-footnote text-label-3">已经到底了</p>
		{/if}
	{/if}

	{#if kind !== 'anime'}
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
	{/if}
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />

{#if kind !== 'anime'}
	<dialog
		bind:this={filterDialog}
		data-sheet="bottom"
		closedby="any"
		aria-label="筛选"
		onclose={() => (filtersOpen = false)}
		class="m-0 mt-auto max-h-[calc(var(--app-h)*0.86)] w-full max-w-none lg:m-auto lg:w-[min(32rem,calc(var(--app-w)-3rem))]"
	>
		<div
			class="flex max-h-[calc(var(--app-h)*0.86)] flex-col overflow-hidden rounded-t-[20px] border-t border-sep bg-elev text-label shadow-float lg:max-h-[min(38rem,calc(var(--app-h)-4rem))] lg:rounded-[16px] lg:border"
		>
			<header class="flex items-center justify-between gap-3 px-5 pt-4 pb-3">
				<h2 class="text-headline text-label">筛选</h2>
				<div class="flex items-center gap-2">
					<button
						type="button"
						onclick={resetFilters}
						class="press h-8 rounded-full px-3 text-[12.5px] font-medium text-label-2 hover:text-label"
					>
						重置
					</button>
					<button
						type="button"
						onclick={() => (filtersOpen = false)}
						class="press h-8 rounded-full bg-accent px-4 text-[12.5px] font-semibold text-accent-label"
					>
						完成
					</button>
				</div>
			</header>

			<div
				class="custom-scroll min-h-0 flex-1 overflow-y-auto px-5 pt-1 pb-[max(1.25rem,var(--safe-bottom))]"
			>
				{#if hasSidebar && pinsStore.items.length > 0}
					<fieldset class="mb-5">
						<legend class="mb-2 text-caption font-medium text-label-2">已固定</legend>
						<ul class="space-y-1.5">
							{#each pinsStore.items as pin (pin.id)}
								<li class="flex items-center gap-1 rounded-full bg-fill-2 pr-1 pl-1">
									<button
										type="button"
										onclick={() => applyQuery(pin.query)}
										class="press h-9 flex-1 truncate rounded-full px-3 text-left text-[12.5px] font-medium text-label"
									>
										{pin.label}
									</button>
									<button
										type="button"
										onclick={() => pinsStore.remove(pin.id)}
										aria-label={`取消固定 ${pin.label}`}
										class="press grid size-8 place-items-center rounded-full text-label-3 hover:bg-fill-3 hover:text-label"
									>
										<X size={12} weight="bold" aria-hidden="true" />
									</button>
								</li>
							{/each}
						</ul>
					</fieldset>
				{/if}

				<fieldset class="mb-5">
					<legend class="mb-2 text-caption font-medium text-label-2">
						{kind === 'tv' ? '剧集分类' : '类型'}
					</legend>
					<div class="flex flex-wrap gap-1.5">
						<Chip size="md" selected={genre === ''} onclick={() => apply({ genre: '' })}>全部</Chip>
						{#each genreChoices as item (item)}
							<Chip size="md" selected={genre === item} onclick={() => apply({ genre: item })}>
								{item}
							</Chip>
						{/each}
					</div>
				</fieldset>

				{#if kind === 'movie'}
					<fieldset class="mb-5">
						<legend class="mb-2 text-caption font-medium text-label-2">地区</legend>
						<div class="flex flex-wrap gap-1.5">
							<Chip size="md" selected={country === ''} onclick={() => apply({ country: '' })}>
								全部
							</Chip>
							{#each countries as item (item)}
								<Chip
									size="md"
									selected={country === item}
									onclick={() => apply({ country: item })}
								>
									{item}
								</Chip>
							{/each}
						</div>
					</fieldset>

					<fieldset>
						<legend class="mb-2 text-caption font-medium text-label-2">评分</legend>
						<div class="flex flex-wrap gap-1.5">
							{#each ranges as item (item.value)}
								<Chip
									size="md"
									selected={range === item.value}
									onclick={() => apply({ range: item.value })}
								>
									{item.label}
								</Chip>
							{/each}
						</div>
					</fieldset>
				{/if}

				<button
					type="button"
					onclick={togglePin}
					aria-pressed={pinned}
					class="press mt-6 inline-flex h-10 w-full items-center justify-center gap-1.5 rounded-[10px] border text-[12.5px] font-medium transition-colors {pinned
						? 'border-transparent bg-accent-soft text-accent-text'
						: 'border-sep bg-fill/60 text-label-2'}"
				>
					<PushPin size={14} weight={pinned ? 'fill' : 'regular'} aria-hidden="true" />
					{pinned ? '已固定这组筛选' : '固定这组筛选'}
				</button>
			</div>
		</div>
	</dialog>
{/if}
