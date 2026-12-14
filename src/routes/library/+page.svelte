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
	import {
		historyStore,
		formatPlaybackTime,
		playbackPercent,
		type HistoryItem
	} from '#lib/stores/history.svelte';
	import { modalStore } from '#lib/stores/modal.svelte';
	import type { DoubanSubject } from '#lib/api/douban';
	import AnimeSourcesOverlay, {
		type AnimePlayed,
		type AnimeSubjectSeed
	} from '#lib/mods/anime/AnimeSourcesOverlay.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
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
		position?: number;
		duration?: number;
	}) {
		const shouldSeek =
			item.position &&
			item.position > 3 &&
			(!item.duration || item.position / item.duration < 0.96);
		const query = [
			`id=${encodeURIComponent(item.id)}`,
			`source=${encodeURIComponent(item.source)}`,
			`title=${encodeURIComponent(item.title)}`,
			`cover=${encodeURIComponent(item.cover ?? '')}`,
			item.episodeIndex !== undefined ? `episodeIndex=${item.episodeIndex}` : '',
			shouldSeek ? `position=${Math.floor(item.position!)}` : ''
		]
			.filter(Boolean)
			.join('&');
		goto(resolve(`/player?${query}`));
	}

	function historyProgressLabel(item: HistoryItem): string {
		if (!item.position || item.position < 1) return '';
		const pct = playbackPercent(item);
		if (pct !== null && pct >= 96) return '已看完';
		if (item.duration && item.duration > 0) {
			return `看到 ${formatPlaybackTime(item.position)} / ${formatPlaybackTime(item.duration)}`;
		}
		return `看到 ${formatPlaybackTime(item.position)}`;
	}

	function clearHistory() {
		modalStore.show({
			title: '清空观看记录',
			content: `将删除全部 ${historyStore.items.length} 条观看记录，无法恢复。`,
			confirmText: '清空记录',
			cancelText: '取消',
			onConfirm: () => {
				void historyStore.clear();
				toast.success('已清空观看记录');
			}
		});
	}

	function removeHistory(item: HistoryItem) {
		historyStore.remove(item.id, item.source, item.episode);
		toast.success('已移出观看记录', {
			action: {
				label: '撤销',
				onClick: () => void historyStore.add(item)
			}
		});
	}

	function removeFavourite(item: { id: string; title: string; source: string; cover?: string }) {
		favouritesStore.remove(item.id, item.source);
		toast.success('已从收藏移出', {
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
			<p class="mt-0.5 text-footnote text-label-3">{subtitle}</p>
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
	{:else if tab === 'favourites'}
		<div class="mt-2 grid grid-cols-3 gap-x-3 gap-y-5 sm:grid-cols-4 md:grid-cols-5">
			{#each favouritesStore.items as item (item.id + item.source)}
				<div class="group/fav relative">
					<PosterCard
						title={item.title}
						art={item.cover ?? ''}
						meta={sourceName(item.source)}
						onclick={() => openStored(item)}
					/>
					<button
						type="button"
						aria-label={`从收藏中移除 ${item.title}`}
						title="移出收藏"
						onclick={() => removeFavourite(item)}
						class="show-on-hover press glass absolute top-1.5 left-1.5 grid size-7 place-items-center rounded-full text-label opacity-0 transition-opacity group-focus-within/fav:opacity-100 group-hover/fav:opacity-100 hover:bg-bad hover:text-white pointer-coarse:size-9"
					>
						<X size={12} weight="bold" aria-hidden="true" />
					</button>
				</div>
			{/each}
		</div>
	{:else}
		<div class="flex items-center justify-between gap-3 px-1 pb-2">
			<span class="tnum text-footnote text-label-3">{historyStore.items.length} 条记录</span>
			<button
				type="button"
				onclick={clearHistory}
				class="press control inline-flex h-7 items-center gap-1 rounded-full px-3 text-footnote text-label-2 transition-colors hover:text-label pointer-coarse:h-11"
			>
				<TrashSimple size={12} aria-hidden="true" />
				清空
			</button>
		</div>
		<ul class="space-y-2">
			{#each historyStore.items as item (item.id + item.source + (item.episode ?? ''))}
				<li
					class="group flex items-center gap-2 rounded-tile border border-sep/60 bg-elev/70 p-2 transition-colors hover:bg-elev"
				>
					<button
						type="button"
						onclick={() => resumeStored(item)}
						class="flex min-w-0 flex-1 items-center gap-3 rounded-control text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
					>
						<div
							class="aspect-2/3 w-11 shrink-0 overflow-hidden rounded-[7px] bg-fill-2 outline-1 -outline-offset-1 outline-black/10 dark:outline-white/10"
						>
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
							<p title={item.title} class="truncate text-body font-semibold text-label">
								{item.title}
							</p>
							<p class="tnum mt-0.5 truncate text-footnote text-label-3">
								{[item.episode, historyProgressLabel(item), sourceName(item.source)]
									.filter(Boolean)
									.join(' · ') || '已观看'}
							</p>
							{#if playbackPercent(item) !== null}
								{@const pct = playbackPercent(item) ?? 0}
								<div
									class="mt-1.5 h-1 w-full max-w-[14rem] overflow-hidden rounded-full bg-fill-2"
									aria-hidden="true"
								>
									<div
										class="h-full rounded-full bg-accent transition-[width]"
										style="width: {pct}%"
									></div>
								</div>
							{/if}
						</div>

						<span
							class="press grid size-8 shrink-0 place-items-center rounded-full bg-accent-soft text-accent-text transition-colors group-hover:bg-accent group-hover:text-accent-label pointer-coarse:size-10"
						>
							<Play size={12} weight="fill" aria-hidden="true" />
						</span>
					</button>

					<button
						type="button"
						aria-label={`从历史中移除 ${item.title}`}
						title="移除记录"
						onclick={() => removeHistory(item)}
						class="tap press grid size-8 shrink-0 place-items-center rounded-full text-label-3 transition-colors hover:bg-fill hover:text-label pointer-coarse:size-11"
					>
						<X size={13} aria-hidden="true" />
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
