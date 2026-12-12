<script lang="ts">
	import { untrack } from 'svelte';
	import { CaretLeft, Play, WarningCircle } from 'phosphor-svelte';
	import { animeApi, describeAnimeError, isDesktop, toAnimeError } from './api';
	import { episodeLabel, hostOf } from './format';
	import type { AnimeError, Road, SearchItem } from './types';

	let {
		ruleId,
		ruleName,
		item,
		played = null,
		onback,
		onplay
	}: {
		ruleId: string;
		ruleName: string;
		item: SearchItem;
		/** Last episode opened in this session, so the grid can mark it. */
		played?: { road: number; episode: number } | null;
		onback: () => void;
		onplay: (session: { roads: Road[]; roadIndex: number; episodeIndex: number }) => void;
	} = $props();

	let roads = $state<Road[]>([]);
	let roadIndex = $state(0);
	let loading = $state(true);
	let error = $state<AnimeError | null>(null);
	let token = 0;
	let loadedKey = '';

	const described = $derived(describeAnimeError(error));
	const road = $derived(roads[roadIndex] ?? roads[0] ?? null);
	const episodes = $derived(
		road ? road.urls.map((_, index) => episodeLabel(road.identifiers, index)) : []
	);
	const sourceHost = $derived(hostOf(item.source));

	async function load() {
		const request = ++token;
		loading = true;
		error = null;
		roads = [];
		roadIndex = 0;
		try {
			const result = await animeApi.chapters(ruleId, item.source);
			if (request !== token) return;
			roads = result;
			roadIndex = played && played.road < result.length ? played.road : 0;
		} catch (cause) {
			if (request !== token) return;
			error = toAnimeError(cause);
		} finally {
			if (request === token) loading = false;
		}
	}

	$effect(() => {
		const key = `${ruleId}|${item.source}`;
		if (key === loadedKey) return;
		loadedKey = key;
		untrack(() => void load());
	});

	function play(episodeIndex: number) {
		if (!road) return;
		onplay({ roads, roadIndex: roads.indexOf(road), episodeIndex });
	}
</script>

<div class="max-w-[60rem]">
	<div class="flex items-center gap-2">
		<button
			type="button"
			onclick={onback}
			class="press -ml-2 inline-flex h-11 items-center gap-1 rounded-full px-2 text-[12.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
		>
			<CaretLeft size={13} weight="bold" aria-hidden="true" />
			返回结果
		</button>
		{#if sourceHost}
			<span class="ml-auto truncate text-[10.5px] text-label-3">{sourceHost}</span>
		{/if}
	</div>

	<header class="mt-3">
		<p class="text-[11px] text-label-3">{ruleName} 规则</p>
		<h2 class="mt-1 text-title-2 text-label">{item.name}</h2>
		{#if road && !loading}
			<p class="mt-1 text-[11.5px] text-label-3">
				{road.name} · {episodes.length} 集
			</p>
		{/if}
	</header>

	{#if loading}
		<div class="mt-6" aria-busy="true" aria-label="正在读取剧集">
			<div class="skeleton h-3 w-24 rounded-full"></div>
			<div class="mt-3 grid grid-cols-4 gap-1.5 sm:grid-cols-5 md:grid-cols-6 lg:grid-cols-8">
				{#each Array.from({ length: 16 }, (_, index) => `e${index}`) as key (key)}
					<div class="skeleton h-11 rounded-[10px]"></div>
				{/each}
			</div>
		</div>
	{:else if error}
		<div
			class="mt-6 flex items-start gap-3 rounded-[14px] border border-sep/60 bg-elev/40 px-4 py-3.5"
		>
			<WarningCircle size={16} class="mt-0.5 shrink-0 text-bad" aria-hidden="true" />
			<div class="min-w-0 flex-1">
				<p class="text-[12.5px] font-medium text-label">{described.title}</p>
				<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">{described.detail}</p>
				<div class="mt-2.5 flex flex-wrap items-center gap-2">
					<button
						type="button"
						onclick={() => void load()}
						class="press inline-flex h-9 items-center rounded-full border border-sep bg-fill/60 px-3.5 text-[11.5px] font-medium text-label hover:bg-fill-2"
					>
						重试
					</button>
					<button
						type="button"
						onclick={onback}
						class="press inline-flex h-9 items-center rounded-full px-3 text-[11.5px] font-medium text-label-3 hover:text-label"
					>
						换一个结果
					</button>
				</div>
			</div>
		</div>
	{:else if roads.length === 0}
		<div class="mt-6 rounded-[14px] border border-sep/60 bg-elev/40 px-4 py-3.5">
			<p class="text-[12.5px] font-medium text-label">这条结果没有剧集</p>
			<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">
				规则解析不到播放线路，可能页面结构变了，也可能这个条目只有介绍页。
			</p>
			<button
				type="button"
				onclick={() => void load()}
				class="press mt-2.5 inline-flex h-9 items-center rounded-full border border-sep bg-fill/60 px-3.5 text-[11.5px] font-medium text-label hover:bg-fill-2"
			>
				重试
			</button>
		</div>
	{:else if road}
		{#if roads.length > 1}
			<section class="mt-5" aria-labelledby="anime-roads">
				<h3 id="anime-roads" class="mb-2 text-caption font-semibold text-label-3">线路</h3>
				<div class="flex flex-wrap gap-1.5">
					{#each roads as entry, index (entry.name + index)}
						<button
							type="button"
							aria-pressed={index === roadIndex}
							onclick={() => (roadIndex = index)}
							class="press inline-flex h-11 max-w-full min-w-0 items-center gap-1.5 rounded-full border px-3.5 text-[12.5px] font-medium transition-colors {index ===
							roadIndex
								? 'border-transparent bg-label text-bg'
								: 'border-sep bg-fill/60 text-label-2 hover:bg-fill hover:text-label'}"
						>
							<span class="truncate">{entry.name}</span>
							<span
								class="tnum shrink-0 text-[10px] {index === roadIndex
									? 'text-bg/60'
									: 'text-label-3'}"
							>
								{entry.urls.length} 集
							</span>
						</button>
					{/each}
				</div>
			</section>
		{/if}

		<section class="mt-5" aria-labelledby="anime-episodes">
			<div class="mb-2 flex items-baseline justify-between gap-3">
				<h3 id="anime-episodes" class="text-caption font-semibold text-label-3">
					{roads.length > 1 ? '选集' : road.name}
				</h3>
				<p class="tnum text-[10.5px] text-label-3">{episodes.length} 集</p>
			</div>
			{#if episodes.length === 0}
				<p
					class="rounded-[12px] border border-sep/60 bg-fill/40 px-3.5 py-3 text-[11.5px] text-label-3"
				>
					这条线路是空的。
				</p>
			{:else}
				<div class="grid grid-cols-4 gap-1.5 sm:grid-cols-5 md:grid-cols-6 lg:grid-cols-8">
					{#each episodes as name, index (index)}
						{@const current =
							Boolean(played) && played?.road === roadIndex && played?.episode === index}
						<button
							type="button"
							onclick={() => play(index)}
							title={name}
							aria-label={`播放 ${name}`}
							class="press flex h-11 min-w-0 items-center justify-center gap-1 rounded-[10px] border px-1.5 text-[11.5px] font-medium transition-colors {current
								? 'border-transparent bg-accent-soft text-accent-text'
								: 'border-sep/70 bg-fill/40 text-label-2 hover:border-sep hover:bg-fill hover:text-label'}"
						>
							{#if current}
								<Play size={9} weight="fill" class="shrink-0" aria-hidden="true" />
							{/if}
							<span class="truncate">{name}</span>
						</button>
					{/each}
				</div>
			{/if}
		</section>

		<p class="mt-5 text-[10.5px] leading-relaxed text-label-3">
			点击集数后会在页面内解析这条线路的播放地址，站点需要嗅探时最多等约 25 秒。
		</p>
	{/if}

	{#if !isDesktop()}
		<p class="mt-4 text-[10.5px] text-label-3">剧集抓取与播放地址解析需要桌面应用。</p>
	{/if}
</div>
