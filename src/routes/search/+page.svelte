<script lang="ts">
	import { SvelteURLSearchParams } from 'svelte/reactivity';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { MagnifyingGlass } from 'phosphor-svelte';
	import { X } from 'phosphor-svelte';
	import { FilmSlate } from 'phosphor-svelte';
	import { Play } from 'phosphor-svelte';
	import { search } from '#lib/api/search';
	import type { DoubanSubject } from '#lib/api/douban';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { searchHistoryStore } from '#lib/stores/search.svelte';
	import { modalStore } from '#lib/stores/modal.svelte';
	import { groupByNameAndTags, sortGroupsByScore, type SearchGroup } from '#lib/utils/ranking';
	import SearchField from '#lib/ui/SearchField.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import AnimeSearchResults from '#lib/mods/anime/AnimeSearchResults.svelte';

	type Tab = 'movie' | 'anime';

	const tabOptions: { value: Tab; label: string }[] = [
		{ value: 'movie', label: '影视' },
		{ value: 'anime', label: '番剧' }
	];

	/* `影视` is the default, so a link without `tab` keeps working. */
	const tab: Tab = $derived(page.url.searchParams.get('tab') === 'anime' ? 'anime' : 'movie');

	let query = $state('');
	let submitted = $state('');
	let loading = $state(false);
	let hasSearched = $state(false);
	let searchError = $state(false);
	let groups = $state<SearchGroup[]>([]);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);
	let token = 0;

	async function runSearch(term: string) {
		const cleaned = term.trim();
		if (!cleaned) return;
		if (settingsStore.selectedApis.length === 0) {
			submitted = cleaned;
			hasSearched = true;
			searchError = false;
			groups = [];
			return;
		}

		const current = ++token;
		loading = true;
		hasSearched = true;
		searchError = false;
		submitted = cleaned;

		try {
			const results = await search(
				cleaned,
				settingsStore.selectedApis,
				settingsStore.customApis,
				settingsStore.yellowFilterEnabled,
				settingsStore.commentaryFilterEnabled
			);
			if (current !== token) return;
			groups = sortGroupsByScore(groupByNameAndTags(results), new Map(), cleaned, false, []);
		} catch (error) {
			console.error('[Search] Failed:', error);
			if (current === token) {
				groups = [];
				searchError = true;
			}
		} finally {
			if (current === token) loading = false;
		}
	}

	function confirmClearHistory() {
		modalStore.show({
			title: '清空搜索记录',
			content: `将删除全部 ${searchHistoryStore.items.length} 条最近搜索记录，无法恢复。`,
			confirmText: '清空记录',
			cancelText: '取消',
			onConfirm: () => searchHistoryStore.clear()
		});
	}

	/* `?q=` carries the term, `tab=anime` the mode; 影视 is the absent default. */
	function navigate(term: string, nextTab: Tab) {
		const params = new SvelteURLSearchParams();
		if (term) params.set('q', term);
		if (nextTab === 'anime') params.set('tab', 'anime');
		const search = params.toString();
		goto(search ? resolve(`/search?${search}`) : resolve('/search'), { replaceState: true });
	}

	function submit(term: string) {
		const cleaned = term.trim();
		if (!cleaned) return;
		searchHistoryStore.add(cleaned);
		query = cleaned;
		navigate(cleaned, tab);
		/* 番剧 reads `?q=` itself; 影视 searches the enabled sources. */
		if (tab === 'movie') runSearch(cleaned);
	}

	/* Switching tab keeps the term: the field holds the URL's value. */
	function setTab(next: Tab) {
		if (next === tab) return;
		const term = query.trim();
		query = term;
		navigate(term, next);
	}

	/* Clearing the field clears the query too, so the other tab starts empty. */
	function handleInput(term: string) {
		query = term;
		if (term.trim()) return;
		submitted = '';
		hasSearched = false;
		groups = [];
		navigate('', tab);
	}

	function openGroup(group: SearchGroup) {
		selected = {
			id: group.id,
			title: group.name,
			cover: group.cover ?? '',
			cover_url: group.cover,
			rate: '',
			types: group.tags
		};
		overlayOpen = true;
	}

	let lastUrlQuery: string | null = null;
	let lastTab: Tab | null = null;

	/* The URL is the source of truth: a shared link, back/forward or a tab switch
	   lands here, and only a term that has not been searched yet refetches. */
	$effect(() => {
		const params = page.url.searchParams;
		const q = params.get('q') ?? '';
		const nextTab: Tab = params.get('tab') === 'anime' ? 'anime' : 'movie';
		const qChanged = q !== lastUrlQuery;
		const tabChanged = nextTab !== lastTab;
		lastUrlQuery = q;
		lastTab = nextTab;

		if (qChanged) query = q;
		if (nextTab === 'movie' && q && (qChanged || tabChanged) && q !== submitted) {
			runSearch(q);
		}
	});
</script>

<div class="mx-auto w-full max-w-3xl px-5 pt-4 pb-16">
	<header class="mb-4 flex flex-wrap items-end justify-between gap-3">
		<div>
			<h1 class="text-title-1 text-label">搜索</h1>
			<p class="mt-0.5 text-footnote text-label-3">
				{tab === 'anime' ? '按中文或日文名搜索番剧' : '搜索电影、剧集或关键词'}
			</p>
		</div>
		<SegmentedControl options={tabOptions} value={tab} onchange={setTab} label="搜索范围" />
	</header>

	<SearchField
		class="mb-4 w-full max-w-lg"
		size="md"
		bind:value={query}
		placeholder={tab === 'anime' ? '番剧名，中文或日文' : '片名、剧名或关键词'}
		oninput={handleInput}
		onsubmit={submit}
	/>

	{#if tab === 'anime'}
		<AnimeSearchResults />
	{:else if !hasSearched}
		<div class="mt-8">
			{#if searchHistoryStore.items.length > 0}
				<div class="mb-3 flex items-center justify-between">
					<h2 class="text-footnote font-semibold text-label-2">最近搜索</h2>
					<button
						type="button"
						onclick={confirmClearHistory}
						class="inline-flex min-h-7 items-center rounded-control px-2 text-footnote text-label-3 transition-colors hover:text-label pointer-coarse:min-h-11"
					>
						清空
					</button>
				</div>
				<ul class="flex flex-wrap gap-2">
					{#each searchHistoryStore.items as item (item)}
						<li>
							<span
								class="inline-flex min-h-7 items-center rounded-full border border-sep bg-fill pl-3 transition-colors hover:bg-fill-2 pointer-coarse:min-h-11"
							>
								<button
									type="button"
									class="py-1 text-footnote text-label"
									onclick={() => submit(item)}
								>
									{item}
								</button>
								<button
									type="button"
									aria-label={`删除搜索记录 ${item}`}
									onclick={() => searchHistoryStore.remove(item)}
									class="grid size-7 place-items-center rounded-full text-label-3 transition-colors hover:text-label pointer-coarse:size-10"
								>
									<X class="size-3" aria-hidden="true" />
								</button>
							</span>
						</li>
					{/each}
				</ul>
			{:else}
				<EmptyState
					icon={MagnifyingGlass}
					title="搜一部想看的"
					description="输入片名，NeoTV 会同时查询启用的片源，并按线路速度排好播放顺序。"
				/>
			{/if}
		</div>
	{:else if loading}
		<div class="mt-6 space-y-0.5" aria-busy="true" aria-label="正在搜索">
			{#each Array.from({ length: 6 }, (_, i) => i) as key (key)}
				<div class="flex items-center gap-3 px-2 py-2">
					<div class="skeleton aspect-2/3 w-9 rounded-[4px]"></div>
					<div class="flex-1 space-y-2">
						<div class="skeleton h-3 w-2/5 rounded-full"></div>
						<div class="skeleton h-2.5 w-1/4 rounded-full"></div>
					</div>
				</div>
			{/each}
		</div>
	{:else if searchError}
		<EmptyState
			icon={FilmSlate}
			title="搜索失败"
			description="网络连接异常或片源暂时无响应。检查网络后重试。"
		>
			{#snippet action()}
				<button
					type="button"
					onclick={() => void runSearch(submitted)}
					class="press inline-flex h-9 items-center rounded-control bg-accent px-4 text-subhead font-medium text-accent-label pointer-coarse:h-11"
				>
					重试
				</button>
			{/snippet}
		</EmptyState>
	{:else if groups.length === 0}
		<EmptyState
			icon={FilmSlate}
			title={settingsStore.selectedApis.length === 0
				? '还没有启用片源'
				: `没有找到「${submitted}」`}
			description={settingsStore.selectedApis.length === 0
				? '去设置里勾选至少一个片源，然后重新搜索。'
				: '换个更短的关键词，或者在设置里增加片源。'}
		>
			{#snippet action()}
				<a
					href={resolve('/settings')}
					class="press inline-flex h-9 items-center rounded-control bg-accent px-4 text-subhead font-medium text-accent-label pointer-coarse:h-11"
				>
					打开设置
				</a>
			{/snippet}
		</EmptyState>
	{:else}
		<div class="mt-6 flex items-baseline justify-between">
			<p class="tnum text-footnote text-label-3">
				找到 <span class="font-medium text-label">{groups.length}</span> 部影片
			</p>
			{#if query !== submitted}
				<span class="text-footnote text-label-3">“{submitted}”</span>
			{/if}
		</div>

		<ul class="mt-1.5 divide-y divide-sep/60">
			{#each groups as group (group.id)}
				<li>
					<button
						type="button"
						onclick={() => openGroup(group)}
						class="group flex w-full items-center gap-3 rounded-control px-2 py-2 text-left transition-colors hover:bg-fill focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
					>
						<div class="aspect-2/3 w-9 shrink-0 overflow-hidden rounded-[5px] bg-fill-2">
							{#if group.cover}
								<CachedImage
									src={group.cover}
									alt=""
									class="size-full object-cover"
									referer="https://movie.douban.com/"
								/>
							{/if}
						</div>

						<div class="min-w-0 flex-1">
							<p title={group.name} class="truncate text-body font-medium text-label">
								{group.name}
							</p>
							<p
								title={[group.year, group.typeName].filter(Boolean).join(' · ')}
								class="mt-0.5 truncate text-footnote text-label-3"
							>
								{[group.year, group.typeName].filter(Boolean).join(' · ') || '可播放'}
							</p>
						</div>

						<span
							class="press grid size-8 shrink-0 place-items-center rounded-control bg-fill text-label-2 transition-colors group-hover:bg-accent group-hover:text-accent-label pointer-coarse:size-10"
						>
							<Play size={12} weight="fill" aria-hidden="true" />
						</span>
					</button>
				</li>
			{/each}
		</ul>
	{/if}

	{#if loading && hasSearched}
		<div class="mt-6 flex justify-center text-label-3">
			<Spinner class="size-4" label="正在比对片源" />
		</div>
	{/if}
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />
