<script lang="ts">
	import { onMount } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { Play, Heart, FilmSlate, Copy } from 'phosphor-svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { searchSubjects, type DoubanSubject } from '#lib/api/douban';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { favouritesStore } from '#lib/stores/favourites.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import Shelf from '#lib/ui/Shelf.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import type { MenuItem } from '#lib/ui/menu-types';
	import { toast } from 'svelte-sonner';

	type Kind = 'movie' | 'tv';

	let kind = $state<Kind>('movie');
	let hot = $state<DoubanSubject[]>([]);
	let latest = $state<DoubanSubject[]>([]);
	let top = $state<DoubanSubject[]>([]);
	let loading = $state(true);
	let failed = $state(false);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);

	const typeOptions = [
		{ value: 'movie' as Kind, label: '电影' },
		{ value: 'tv' as Kind, label: '剧集' }
	];

	const kindLabel = $derived(kind === 'movie' ? '电影' : '剧集');
	const featured = $derived(hot[0] ?? latest[0] ?? null);
	const enabledCount = $derived(
		settingsStore.selectedApis.length + settingsStore.customApis.length
	);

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
		const favourited = favouritesStore.has(subject.id, 'douban');
		return [
			{ id: 'sources', label: '查看片源', icon: Play, onSelect: () => openSubject(subject) },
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

	async function fetchKind(next: Kind): Promise<KindRows> {
		const cached = rowsByKind.get(next);
		if (cached) return cached;
		const pending = pendingByKind.get(next);
		if (pending) return pending;

		const request = (async () => {
			/* 豆瓣 only serves 最新 / 豆瓣高分 for movies; TV charts use 热门
			   with the matching sort, or those rows come back empty. */
			const latestQuery: { tag: string; sort: 'time' } =
				next === 'movie' ? { tag: '最新', sort: 'time' } : { tag: '热门', sort: 'time' };
			const topQuery: { tag: string; sort: 'rank' } =
				next === 'movie' ? { tag: '豆瓣高分', sort: 'rank' } : { tag: '热门', sort: 'rank' };

			const [hotList, latestList, topList] = await Promise.all([
				searchSubjects({ type: next, tag: '热门', sort: 'recommend', page_limit: 18 }),
				searchSubjects({ type: next, ...latestQuery, page_limit: 18 }),
				searchSubjects({ type: next, ...topQuery, page_limit: 18 })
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
			pendingByKind.delete(next);
		}
	}

	async function load(next: Kind) {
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
	function prefetch(next: Kind) {
		if (rowsByKind.has(next) || pendingByKind.has(next)) return;
		setTimeout(() => {
			void fetchKind(next).catch(() => {});
		}, 1400);
	}

	onMount(async () => {
		await load(kind);
		prefetch(kind === 'movie' ? 'tv' : 'movie');
	});

	function changeKind(next: Kind) {
		kind = next;
		load(next);
	}
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key === 'Escape' && overlayOpen) overlayOpen = false;
	}}
/>

<div class="mx-auto w-full max-w-[96rem] px-(--page-x) pt-4 pb-10">
	<header class="mb-5 flex flex-wrap items-end justify-between gap-3">
		<div>
			<h1 class="text-title-1 text-label">发现</h1>
			<p class="mt-0.5 text-[11px] text-label-3">
				豆瓣推荐，{enabledCount} 条片源待比对
			</p>
		</div>
		<SegmentedControl
			options={typeOptions}
			value={kind}
			onchange={(value) => changeKind(value)}
			label="内容类型"
		/>
	</header>

	{#if featured}
		<section aria-labelledby="featured-title" class="animate-rise mb-9">
			<div class="relative overflow-hidden rounded-[20px] bg-elev shadow-panel">
				<div class="absolute inset-0" aria-hidden="true">
					<CachedImage
						src={featured.cover}
						alt=""
						class="hero-wash size-full scale-110 object-cover opacity-[0.13] blur-2xl saturate-125 dark:opacity-30"
						referer="https://movie.douban.com/"
						lazy={false}
						priority
					/>
					<div class="absolute inset-0 bg-linear-to-r from-bg via-bg/92 to-bg/70 dark:hidden"></div>
					<div
						class="absolute inset-0 hidden bg-linear-to-r from-bg via-bg/80 to-bg/25 dark:block"
					></div>
					<div
						class="absolute inset-0 bg-linear-to-t from-bg/55 via-transparent to-transparent"
					></div>
				</div>

				<div class="relative flex items-center gap-5 p-4 sm:gap-6 sm:p-6 lg:gap-8 lg:p-8">
					<button
						type="button"
						onclick={() => openSubject(featured)}
						class="hidden w-[8rem] shrink-0 overflow-hidden rounded-[12px] shadow-float transition-[scale] duration-(--dur-3) ease-(--ease-standard) outline-none hover:scale-[1.015] focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent sm:block lg:w-[9.5rem]"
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

					<div class="min-w-0 flex-1">
						<h2
							id="featured-title"
							class="text-shadow-hero text-[1.75rem] leading-[1.06] font-bold tracking-[-0.025em] text-balance text-label sm:text-[2.125rem] lg:text-[2.5rem]"
						>
							{featured.title}
						</h2>
						<div
							class="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-label-2"
						>
							{#if featured.rate}
								<span class="font-semibold text-accent-text">豆瓣 {featured.rate}</span>
							{/if}
							<span>{kindLabel}</span>
							<span class="text-label-3">{enabledCount} 个片源待比对</span>
						</div>

						<div class="mt-4 flex flex-wrap items-center gap-2">
							<button
								type="button"
								onclick={() => openSubject(featured)}
								class="press inline-flex h-9 items-center gap-1.5 rounded-[9px] bg-accent px-4 text-[13px] font-semibold text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.4),0_4px_14px_-6px_rgba(0,0,0,0.55)] transition-[filter] hover:brightness-105"
							>
								<Play size={13} weight="fill" aria-hidden="true" />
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
					</div>
				</div>
			</div>
		</section>
	{/if}

	{#if loading && hot.length === 0}
		<!-- The skeleton has to have the shape the page is about to take: hero,
		     then shelves of the same card size and caption heights. -->
		<div class="animate-fade" aria-busy="true" aria-label="正在载入推荐">
			<div class="mb-9 rounded-[20px] bg-elev/70 p-4 sm:p-6 lg:p-8">
				<div class="flex items-center gap-5 sm:gap-6 lg:gap-8">
					<div
						class="skeleton hidden aspect-2/3 w-[8rem] shrink-0 rounded-[12px] sm:block lg:w-[9.5rem]"
					></div>
					<div class="min-w-0 flex-1">
						<div class="skeleton h-8 w-[min(18rem,65%)] rounded-full sm:h-9 lg:h-10"></div>
						<div class="skeleton mt-3 h-3 w-[min(13rem,45%)] rounded-full"></div>
						<div class="mt-5 flex gap-2">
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
					{#each hot.slice(1) as subject (subject.id)}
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
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />
