<script lang="ts">
	import { onMount } from 'svelte';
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
	import { groupByNameAndTags, sortGroupsByScore, type SearchGroup } from '#lib/utils/ranking';
	import SearchField from '#lib/ui/SearchField.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';

	let query = $state('');
	let submitted = $state('');
	let loading = $state(false);
	let hasSearched = $state(false);
	let groups = $state<SearchGroup[]>([]);
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);
	let token = 0;

	const totalLines = $derived(groups.reduce((sum, group) => sum + group.sources.length, 0));

	async function runSearch(term: string) {
		const cleaned = term.trim();
		if (!cleaned) return;
		if (settingsStore.selectedApis.length === 0) {
			submitted = cleaned;
			hasSearched = true;
			groups = [];
			return;
		}

		const current = ++token;
		loading = true;
		hasSearched = true;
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
			const isMovie = false;
			groups = sortGroupsByScore(groupByNameAndTags(results), new Map(), cleaned, isMovie, []);
		} catch (error) {
			console.error('[Search] Failed:', error);
			if (current === token) groups = [];
		} finally {
			if (current === token) loading = false;
		}
	}

	function submit(term: string) {
		const cleaned = term.trim();
		if (!cleaned) return;
		searchHistoryStore.add(cleaned);
		query = cleaned;
		goto(resolve(`/search?q=${encodeURIComponent(cleaned)}`), { replaceState: true });
		runSearch(cleaned);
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

	onMount(() => {
		const q = page.url.searchParams.get('q') ?? '';
		if (q) {
			query = q;
			lastUrlQuery = q;
			runSearch(q);
		}
	});

	$effect(() => {
		const q = page.url.searchParams.get('q');
		if (q && q !== lastUrlQuery) {
			lastUrlQuery = q;
			query = q;
			runSearch(q);
		}
	});
</script>

<div class="mx-auto w-full max-w-3xl px-5 pt-4 pb-16">
	<header class="mb-4">
		<h1 class="text-title-1 text-label">搜索</h1>
		<p class="mt-0.5 text-[11px] text-label-3">一次搜索，比对所有已启用的片源</p>
	</header>

	<SearchField
		class="mb-4 w-full max-w-lg"
		size="md"
		value={query}
		placeholder="片名、剧名或关键词"
		onsubmit={submit}
	/>

	{#if !hasSearched}
		<div class="mt-8">
			{#if searchHistoryStore.items.length > 0}
				<div class="mb-3 flex items-center justify-between">
					<h2 class="text-footnote font-semibold text-label-2">最近搜索</h2>
					<button
						type="button"
						onclick={() => searchHistoryStore.clear()}
						class="rounded-[4px] px-1.5 py-0.5 text-[11px] text-label-3 transition-colors hover:text-label"
					>
						清空
					</button>
				</div>
				<ul class="flex flex-wrap gap-2">
					{#each searchHistoryStore.items as item (item)}
						<li>
							<span
								class="inline-flex h-[22px] items-center rounded-[5px] border border-sep bg-fill pl-2.5 transition-colors hover:bg-fill-2"
							>
								<button type="button" class="text-[11px] text-label" onclick={() => submit(item)}>
									{item}
								</button>
								<button
									type="button"
									aria-label={`删除搜索记录 ${item}`}
									onclick={() => searchHistoryStore.remove(item)}
									class="grid size-6 place-items-center rounded-full text-label-3 transition-colors hover:text-label"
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
					class="press inline-flex h-[26px] items-center rounded-[5px] bg-accent px-3 text-[12px] font-medium text-accent-label"
				>
					打开设置
				</a>
			{/snippet}
		</EmptyState>
	{:else}
		<div class="mt-6 flex items-baseline justify-between">
			<p class="text-[11px] text-label-3">
				<span class="font-medium text-label">{groups.length}</span> 部影片 ·
				<span class="font-medium text-label">{totalLines}</span> 条线路
			</p>
			{#if query !== submitted}
				<span class="text-[10px] text-label-3">“{submitted}”</span>
			{/if}
		</div>

		<ul class="mt-1.5 divide-y divide-sep/60">
			{#each groups as group (group.id)}
				<li>
					<button
						type="button"
						onclick={() => openGroup(group)}
						class="group flex w-full items-center gap-3 rounded-[5px] px-2 py-2 text-left transition-colors hover:bg-fill focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
					>
						<div class="aspect-2/3 w-9 shrink-0 overflow-hidden rounded-[4px] bg-fill-2">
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
							<p class="truncate text-[12px] font-medium text-label">{group.name}</p>
							<p class="mt-0.5 truncate text-[10px] text-label-3">
								{[group.year, group.typeName, `${group.sources.length} 条线路`]
									.filter(Boolean)
									.join(' · ')}
							</p>
						</div>

						<span class="hidden max-w-[14rem] shrink-0 truncate text-[10px] text-label-3 sm:block">
							{group.sources
								.slice(0, 3)
								.map((scored) => scored.result.source_name)
								.join(' · ')}
						</span>

						<span
							class="press grid size-7 shrink-0 place-items-center rounded-[5px] bg-fill text-label-2 transition-colors group-hover:bg-accent group-hover:text-accent-label"
						>
							<Play size={11} weight="fill" aria-hidden="true" />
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
