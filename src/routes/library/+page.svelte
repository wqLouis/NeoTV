<script lang="ts">
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { onMount } from 'svelte';
	import { Heart } from 'phosphor-svelte';
	import { ClockCounterClockwise } from 'phosphor-svelte';
	import { API_SITES } from '#lib/api/constants';
	import { Play } from 'phosphor-svelte';
	import { TrashSimple } from 'phosphor-svelte';
	import { X } from 'phosphor-svelte';
	import { favouritesStore, type FavouriteItem } from '#lib/stores/favourites.svelte';
	import { historyStore, type HistoryItem } from '#lib/stores/history.svelte';
	import type { DoubanSubject } from '#lib/api/douban';
	import AnimeSourcesOverlay, {
		type AnimePlayed,
		type AnimeSubjectSeed
	} from '#lib/mods/anime/AnimeSourcesOverlay.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import VideoSourceOverlay from '#lib/components/VideoSourceOverlay.svelte';
	import DownloadsList from '#lib/components/DownloadsList.svelte';
	import { toast } from 'svelte-sonner';

	type Tab = 'favourites' | 'history' | 'downloads';

	function sourceName(code: string): string {
		if (code === 'douban') return '豆瓣';
		if (code === 'bangumi') return '番剧';
		return API_SITES[code]?.name ?? code;
	}

	let tab = $state<Tab>('favourites');
	let selected = $state<DoubanSubject | null>(null);
	let overlayOpen = $state(false);

	/* 番剧 rows open the Bangumi source panel, never the 豆瓣 one. */
	let animeSelected = $state<AnimeSubjectSeed | null>(null);
	let animePlayed = $state<AnimePlayed | null>(null);
	let animeOverlayOpen = $state(false);

	const tabs = [
		{ value: 'favourites' as Tab, label: '收藏' },
		{ value: 'history' as Tab, label: '历史' },
		{ value: 'downloads' as Tab, label: '下载' }
	];

	/* A tab is valid when the URL asks for it; anything else stays where it is. */
	function isTab(value: string | null): value is Tab {
		return value === 'favourites' || value === 'history' || value === 'downloads';
	}

	const items = $derived(
		tab === 'favourites' ? favouritesStore.items : tab === 'history' ? historyStore.items : []
	);

	const subtitle = $derived(
		tab === 'downloads'
			? '下载到本机的影片，断网也能看'
			: tab === 'history'
				? '看过的进度，只保存在这台设备'
				: '收藏的条目，只保存在这台设备'
	);

	onMount(() => {
		const requested = page.url.searchParams.get('tab');
		if (isTab(requested)) tab = requested;
	});

	$effect(() => {
		const requested = page.url.searchParams.get('tab');
		if (isTab(requested)) tab = requested;
	});

	function changeTab(next: Tab) {
		tab = next;
		goto(resolve(`/library?tab=${next}`), { replaceState: true });
	}

	function openTitle(title: string, id: string, cover?: string) {
		selected = { id, title, cover: cover ?? '', cover_url: cover, rate: '', types: [] };
		overlayOpen = true;
	}

	/** A stored row is a subject id and a poster; the 番剧 panel fetches the rest. */
	function openAnime(id: string, title: string, cover?: string) {
		animeSelected = { id: Number(id), title, cover };
		animePlayed = null;
		animeOverlayOpen = true;
	}

	function openStored(item: FavouriteItem | HistoryItem) {
		if (item.source === 'bangumi') openAnime(item.id, item.title, item.cover);
		else openTitle(item.title, item.id, item.cover);
	}

	/**
	 * 番剧 history resumes in its own panel, on the stored rule and episode —
	 * `/player` is the AppleCMS player and knows nothing about Kazumi rules. A
	 * record written before those fields existed opens the panel with no
	 * pre-selection instead.
	 */
	function resumeStored(item: HistoryItem) {
		if (item.source !== 'bangumi') {
			resume(item);
			return;
		}
		const subjectId = Number(item.id);
		animeSelected = { id: subjectId, title: item.title, cover: item.cover };
		animePlayed =
			item.ruleId && item.episodeUrl
				? {
						subjectId,
						ruleId: item.ruleId,
						source: '',
						road: 0,
						episode: item.episodeIndex ?? 0,
						episodeUrl: item.episodeUrl
					}
				: null;
		animeOverlayOpen = true;
	}

	function resume(item: {
		id: string;
		source: string;
		title: string;
		cover?: string;
		episodeIndex?: number;
	}) {
		const query = [
			`id=${encodeURIComponent(item.id)}`,
			`source=${encodeURIComponent(item.source)}`,
			`title=${encodeURIComponent(item.title)}`,
			`cover=${encodeURIComponent(item.cover ?? '')}`,
			item.episodeIndex !== undefined ? `episodeIndex=${item.episodeIndex}` : ''
		]
			.filter(Boolean)
			.join('&');
		goto(resolve(`/player?${query}`));
	}

	async function clearHistory() {
		await historyStore.clear();
	}

	function removeFavourite(item: { id: string; title: string; source: string; cover?: string }) {
		favouritesStore.remove(item.id, item.source);
		toast.success('已取消收藏', {
			action: {
				label: '撤销',
				onClick: () =>
					favouritesStore.add({
						id: item.id,
						title: item.title,
						source: item.source,
						cover: item.cover
					})
			}
		});
	}
</script>

<div class="mx-auto w-full max-w-3xl px-5 pt-4 pb-16">
	<!--
		Title block and tabs are the only two things in the header: the control
		either shares the title's line or takes the next one, left-aligned with
		it. Anything else (清空) lives on the list it acts on.
	-->
	<header class="mb-4 flex flex-wrap items-end justify-between gap-x-3 gap-y-2">
		<div class="min-w-0">
			<h1 class="text-title-1 text-label">片库</h1>
			<p class="mt-0.5 text-[11px] text-label-3">{subtitle}</p>
		</div>
		<SegmentedControl
			class="shrink-0"
			options={tabs}
			value={tab}
			onchange={(value) => changeTab(value)}
			label="片库分类"
		/>
	</header>

	{#if tab === 'downloads'}
		<DownloadsList active={tab === 'downloads'} />
	{:else if items.length === 0}
		{#if tab === 'favourites'}
			<EmptyState
				icon={Heart}
				title="还没有收藏"
				description="在任意影片的片源面板里点一下心形，它就会出现在这里。"
			>
				{#snippet action()}
					<Button variant="primary" size="md" onclick={() => goto(resolve('/browse'))}>
						去浏览
					</Button>
				{/snippet}
			</EmptyState>
		{:else}
			<EmptyState
				icon={ClockCounterClockwise}
				title="还没有观看记录"
				description="开始播放后，进度会自动记在这里，下次接着看。"
			>
				{#snippet action()}
					<Button variant="primary" size="md" onclick={() => goto(resolve('/'))}>去发现</Button>
				{/snippet}
			</EmptyState>
		{/if}
	{:else}
		<!-- 清空 belongs to the list, not the header: it clears what it sits on. -->
		{#if tab === 'history'}
			<div class="flex items-center justify-between gap-3 px-2 pb-1">
				<span class="tnum text-caption text-label-3">{items.length} 条记录</span>
				<button
					type="button"
					onclick={clearHistory}
					class="press control inline-flex h-[22px] items-center gap-1 rounded-[5px] px-2 text-[11px] text-label-2 transition-colors hover:text-label"
				>
					<TrashSimple size={11} aria-hidden="true" />
					清空
				</button>
			</div>
		{/if}
		<ul class="divide-y divide-sep/60">
			{#each items as item (item.id + item.source + (item.episode ?? ''))}
				<li class="group flex items-center gap-2 py-1.5">
					<button
						type="button"
						onclick={() =>
							tab === 'favourites' ? openStored(item) : resumeStored(item as HistoryItem)}
						class="flex min-w-0 flex-1 items-center gap-3 rounded-[5px] px-2 py-1.5 text-left transition-colors hover:bg-fill focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent"
					>
						<div class="aspect-2/3 w-9 shrink-0 overflow-hidden rounded-[4px] bg-fill-2">
							{#if item.cover}
								<CachedImage
									src={item.cover}
									alt=""
									class="size-full object-cover"
									referer={item.source === 'bangumi' ? undefined : 'https://movie.douban.com/'}
								/>
							{/if}
						</div>

						<div class="min-w-0 flex-1">
							<p class="truncate text-[12px] font-medium text-label">{item.title}</p>
							<p class="mt-0.5 truncate text-[10px] text-label-3">
								{#if tab === 'history'}
									{[
										'episode' in item ? item.episode : undefined,
										'source' in item ? sourceName(item.source) : undefined
									]
										.filter(Boolean)
										.join(' · ') || '已观看'}
								{:else}
									{sourceName('source' in item ? item.source : 'douban')} · 已收藏
								{/if}
							</p>
						</div>

						<span
							class="press grid size-7 shrink-0 place-items-center rounded-[5px] bg-fill text-label-2 transition-colors group-hover:bg-accent group-hover:text-accent-label"
						>
							<Play size={11} weight="fill" aria-hidden="true" />
						</span>
					</button>

					<button
						type="button"
						aria-label={`从${tab === 'favourites' ? '收藏' : '历史'}中移除 ${item.title}`}
						onclick={() =>
							tab === 'favourites'
								? removeFavourite(item)
								: historyStore.remove(
										item.id,
										'source' in item ? item.source : '',
										'episode' in item ? item.episode : undefined
									)}
						class="tap press grid size-7 shrink-0 place-items-center rounded-[5px] text-label-3 transition-colors hover:bg-fill hover:text-label"
					>
						<X size={11} aria-hidden="true" />
					</button>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<VideoSourceOverlay item={selected} bind:open={overlayOpen} />
<AnimeSourcesOverlay
	bind:open={animeOverlayOpen}
	subject={animeSelected}
	bind:played={animePlayed}
/>
