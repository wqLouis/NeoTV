<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import {
		House,
		Compass,
		MagnifyingGlass,
		Heart,
		ClockCounterClockwise,
		DownloadSimple,
		GearSix,
		Play,
		FunnelSimple,
		X
	} from 'phosphor-svelte';
	import TrafficLights from '#lib/components/TrafficLights.svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { pinsStore } from '#lib/stores/pins.svelte';
	import { historyStore, formatPlaybackTime } from '#lib/stores/history.svelte';

	let {
		open,
		showTrafficLights,
		dragRegion
	}: {
		open: boolean;
		showTrafficLights: boolean;
		dragRegion: boolean;
	} = $props();

	const sections = [
		{
			label: '发现',
			items: [
				{ label: '首页', icon: House, path: '/' },
				{ label: '浏览', icon: Compass, path: '/browse' },
				{ label: '搜索', icon: MagnifyingGlass, path: '/search' }
			]
		},
		{
			label: '片库',
			items: [
				{ path: '/library?tab=favourites', label: '收藏', icon: Heart },
				{ path: '/library?tab=history', label: '历史', icon: ClockCounterClockwise },
				{ path: '/library?tab=downloads', label: '下载', icon: DownloadSimple }
			]
		}
	] as const;

	const activeLibraryTab = $derived(page.url.searchParams.get('tab') ?? 'favourites');
	const resumeItem = $derived(historyStore.items.find((item) => item.source !== 'bangumi'));

	function isActive(itemPath: string, currentPath: string): boolean {
		if (itemPath === '/') return currentPath === '/';
		if (itemPath.startsWith('/library')) {
			const tab = new URLSearchParams(itemPath.split('?')[1] ?? '').get('tab') ?? 'favourites';
			return currentPath === '/library' && activeLibraryTab === tab;
		}
		return currentPath === itemPath || currentPath.startsWith(itemPath + '/');
	}

	function openResume() {
		const item = resumeItem;
		if (!item) return;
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
</script>

<!--
	Closed, the panel is 0 wide and invisible, so its box must cost the row
	exactly nothing. The start margin is the safe-area inset (up to 2rem on a
	phone with round corners), so the end margin has to cancel that same value,
	not a flat half-rem — otherwise the whole app leans right by the difference.
-->
<aside
	class="material-sidebar relative z-40 m-2 mr-0 flex shrink-0 flex-col overflow-hidden rounded-[18px] transition-[width,margin,opacity] duration-(--dur-3) ease-(--ease-standard)"
	style="width: {open ? '14.5rem' : '0rem'}; margin-inline-end: {open
		? '0rem'
		: 'calc(0px - max(0.5rem, var(--safe-left), var(--corner-safe)))'}; margin-top: calc(0.5rem + var(--safe-top)); margin-bottom: calc(0.5rem + var(--safe-bottom)); margin-left: max(0.5rem, var(--safe-left), var(--corner-safe)); opacity: {open
		? 1
		: 0};"
	aria-label="主导航"
	aria-hidden={!open}
	inert={!open}
	data-tauri-drag-region={dragRegion ? 'deep' : undefined}
>
	<div
		class="flex shrink-0 items-center px-4"
		style="height: {showTrafficLights ? '44px' : '10px'}"
	>
		{#if showTrafficLights}
			<div><TrafficLights /></div>
		{/if}
	</div>

	<nav class="min-h-0 flex-1 overflow-y-auto overscroll-contain px-2.5 pt-1 pb-3">
		{#each sections as section (section.label)}
			<div class="mb-4">
				<p class="mb-1 px-2 text-footnote font-semibold text-label-3">{section.label}</p>
				<ul class="space-y-px">
					{#each section.items as item (item.path)}
						{@const active = isActive(item.path, page.url.pathname)}
						<li>
							<a
								href={resolve(item.path)}
								aria-current={active ? 'page' : undefined}
								class="group flex h-8 items-center gap-2 rounded-control px-2.5 text-body transition-colors
									{active
									? 'bg-accent/16 font-medium text-accent-text'
									: 'text-label-2 hover:bg-fill hover:text-label'}"
							>
								<item.icon
									size={16}
									weight={active ? 'fill' : 'regular'}
									class="shrink-0 {active
										? 'text-accent-text'
										: 'text-label-3 group-hover:text-label-2'}"
									aria-hidden="true"
								/>
								<span class="truncate">{item.label}</span>
							</a>
						</li>
					{/each}
				</ul>
			</div>
		{/each}

		{#if pinsStore.items.length > 0}
			<div class="mb-4">
				<p class="mb-1 px-2 text-footnote font-semibold text-label-3">筛选</p>
				<ul class="space-y-px">
					{#each pinsStore.items as pin (pin.id)}
						{@const active =
							page.url.pathname === '/browse' && page.url.searchParams.toString() === pin.query}
						<li class="group/pin relative">
							<a
								href="{resolve('/browse')}?{pin.query}"
								aria-current={active ? 'page' : undefined}
								class="flex h-8 items-center gap-2 rounded-control pr-7 pl-2.5 text-body transition-colors
									{active
									? 'bg-accent/16 font-medium text-accent-text'
									: 'text-label-2 hover:bg-fill hover:text-label'}"
							>
								<FunnelSimple
									size={16}
									weight={active ? 'fill' : 'regular'}
									class="shrink-0 {active
										? 'text-accent-text'
										: 'text-label-3 group-hover/pin:text-label-2'}"
									aria-hidden="true"
								/>
								<span class="truncate">{pin.label}</span>
							</a>
							<button
								type="button"
								onclick={() => pinsStore.remove(pin.id)}
								aria-label={`取消固定 ${pin.label}`}
								title="取消固定"
								class="show-on-hover press absolute top-1/2 right-1 grid size-6 -translate-y-1/2 place-items-center rounded-[6px] text-label-3 opacity-0 transition-opacity group-focus-within/pin:opacity-100 group-hover/pin:opacity-100 hover:bg-fill-2 hover:text-label"
							>
								<X size={11} weight="bold" aria-hidden="true" />
							</button>
						</li>
					{/each}
				</ul>
			</div>
		{/if}
	</nav>

	<div class="shrink-0 space-y-1.5 px-2.5 pb-3">
		{#if resumeItem}
			<button
				type="button"
				onclick={openResume}
				class="group flex w-full items-center gap-2 rounded-tile border border-sep/60 bg-fill/40 p-2 text-left transition-colors hover:bg-fill"
				title={resumeItem.title}
			>
				<div class="aspect-2/3 w-7 shrink-0 overflow-hidden rounded-[4px] bg-fill-2">
					<CachedImage
						src={resumeItem.cover ?? ''}
						alt=""
						class="size-full object-cover"
						referer="https://movie.douban.com/"
					/>
				</div>
				<div class="min-w-0 flex-1">
					<p class="tnum truncate text-caption-2 text-label-3">
						{[
							'继续观看',
							resumeItem.episode,
							resumeItem.position && resumeItem.position >= 3
								? formatPlaybackTime(resumeItem.position)
								: ''
						]
							.filter(Boolean)
							.join(' · ')}
					</p>
					<p class="truncate text-footnote font-medium text-label">{resumeItem.title}</p>
				</div>
				<Play size={11} weight="fill" class="shrink-0 text-label-3" aria-hidden="true" />
			</button>
		{/if}

		<a
			href={resolve('/settings')}
			aria-current={page.url.pathname === '/settings' ? 'page' : undefined}
			class="group flex h-8 items-center gap-2 rounded-control px-2.5 text-body transition-colors
				{page.url.pathname === '/settings'
				? 'bg-accent/16 font-medium text-accent-text'
				: 'text-label-2 hover:bg-fill hover:text-label'}"
		>
			<GearSix
				size={16}
				weight={page.url.pathname === '/settings' ? 'fill' : 'regular'}
				class="shrink-0 {page.url.pathname === '/settings'
					? 'text-accent-text'
					: 'text-label-3 group-hover:text-label-2'}"
				aria-hidden="true"
			/>
			设置
		</a>
	</div>
</aside>
