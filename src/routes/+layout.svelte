<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { afterNavigate, onNavigate } from '$app/navigation';
	import { morphing } from '#lib/utils/morph';
	import { onMount } from 'svelte';
	import {
		House,
		Compass,
		MagnifyingGlass,
		Heart,
		ClockCounterClockwise,
		DownloadSimple,
		GearSix,
		CaretLeft,
		SidebarSimple,
		Play,
		FunnelSimple,
		X
	} from 'phosphor-svelte';
	import Sonner from '#lib/components/ui/sonner/sonner.svelte';
	import TrafficLights from '#lib/components/TrafficLights.svelte';
	import Modal from '#lib/components/Modal.svelte';
	import SearchField from '#lib/ui/SearchField.svelte';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import { themeStore } from '#lib/stores/theme.svelte';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { pinsStore } from '#lib/stores/pins.svelte';
	import { shellStore } from '#lib/stores/shell.svelte';
	import { systemPaletteStore } from '#lib/stores/palette.svelte';
	import { applyWindowDecorations } from '#lib/utils/window-chrome';
	import { initSystemInsets, setSystemBarAppearance } from '#lib/utils/system-insets';
	import { modalStore } from '#lib/stores/modal.svelte';
	import { historyStore } from '#lib/stores/history.svelte';
	import { platform } from '@tauri-apps/plugin-os';
	import { isTauri } from '@tauri-apps/api/core';
	import './layout.css';

	let { children } = $props();

	/* Custom window controls only make sense while the window is frameless. */
	let chromeLights = $state(false);
	const showTrafficLights = $derived(chromeLights && !settingsStore.useSystemDecorations);
	/*
	 * The window is frameless, so the chrome has to supply the title bar.
	 * Tauri's injected `data-tauri-drag-region` handler does the work: drag on
	 * press, toggle maximize on double click, and it already steps around
	 * buttons, links and fields. The handler only exists on desktop, so the
	 * attribute stays off on phones and with a real title bar.
	 */
	let desktopWindow = $state(false);
	const dragRegion = $derived(desktopWindow && !settingsStore.useSystemDecorations);
	let searchValue = $state('');
	/*
	 * Forward needs a position, not a length: keep an index in history.state so
	 * back/forward availability survives reloads and back-then-forward.
	 */
	const compactTabs = [
		{ path: '/', label: '首页', icon: House },
		{ path: '/browse', label: '浏览', icon: Compass },
		{ path: '/search', label: '搜索', icon: MagnifyingGlass },
		{ path: '/library', label: '片库', icon: Heart }
	] as const;

	/*
	 * Touch devices that are wide enough to be held like a tablet get the
	 * foldable-style control rail: actions on top, destinations in a capsule
	 * below, no bar covering the last row. Phones keep the tab bar, desktops
	 * keep the sidebar.
	 */
	const railTabs = [
		{ path: '/', label: '首页', icon: House },
		{ path: '/browse', label: '浏览', icon: Compass },
		{ path: '/library', label: '片库', icon: Heart }
	] as const;

	/* Rail selection: index of the active destination, -1 when there is none. */
	const railIndex = $derived(
		railTabs.findIndex((tab) =>
			tab.path === '/' ? page.url.pathname === '/' : page.url.pathname.startsWith(tab.path)
		)
	);
	const railSearchActive = $derived(page.url.pathname === '/search');

	/*
	 * Three chromes, one rule each:
	 *   narrow viewport            → bottom tab bar (phones, split windows)
	 *   wide viewport + touch      → side rails (tablets, foldables)
	 *   wide viewport + pointer    → desktop sidebar
	 */
	let narrow = $state(true);
	let touch = $state(false);

	/*
	 * The selection pill can be dragged along the tab bar: it tracks the
	 * pointer, snaps tab to tab, and lands on the tab under it on release.
	 */
	let scrubX = $state<number | null>(null);
	let scrubIndex = $state<number | null>(null);
	let scrubbing = $state(false);
	let slotWidth = $state(0);
	let suppressTabClick = false;

	function endScrub() {
		scrubX = null;
		scrubIndex = null;
		scrubbing = false;
		/* Measurements are visual px; discard them so the pill falls back to
		   its percentage position instead of a stale, zoom-scaled offset. */
		slotWidth = 0;
	}

	/*
	 * Attached as an action so the nav stays a plain landmark: pointer capture
	 * would retarget the click and stop the links from navigating.
	 */
	function tabScrub(node: HTMLElement) {
		let pointerId = -1;
		let startX = 0;
		let startY = 0;
		let baseX = 0;
		let active = false;
		let rects: DOMRect[] = [];

		const stopDragStart = (event: DragEvent) => event.preventDefault();

		const reset = () => {
			window.removeEventListener('pointermove', onMove);
			window.removeEventListener('pointerup', onEnd);
			window.removeEventListener('pointercancel', onEnd);
			window.removeEventListener('dragstart', stopDragStart, true);
			active = false;
		};

		const onMove = (event: PointerEvent) => {
			if (event.pointerId !== pointerId) return;
			const dx = event.clientX - startX;
			const dy = event.clientY - startY;
			if (!active) {
				if (Math.hypot(dx, dy) < 8) return;
				if (Math.abs(dx) <= Math.abs(dy)) {
					reset();
					return;
				}
				active = true;
				scrubbing = true;
			}
			const room = slotWidth * (rects.length - 1);
			scrubX = Math.max(0, Math.min(room, baseX + dx));
			scrubIndex = Math.round(scrubX / (slotWidth || 1));
		};

		const onEnd = (event: PointerEvent) => {
			if (event.pointerId !== pointerId) return;
			const moved = active;
			reset();
			if (!moved) {
				endScrub();
				return;
			}
			suppressTabClick = true;
			setTimeout(() => (suppressTabClick = false), 160);
			const target = scrubIndex;
			const tab = target === null ? undefined : compactTabs[target];
			/* Snap: the pill always settles dead centre in its slot. */
			scrubbing = false;
			scrubX = (target ?? compactIndex) * slotWidth;
			if (!tab || target === compactIndex) {
				endScrub();
				return;
			}
			/* Keep the pill parked on the chosen tab while the page loads. */
			void goto(resolve(tab.path));
		};

		const onPointerDown = (event: PointerEvent) => {
			if (event.pointerType === 'mouse' && event.button !== 0) return;
			const link = (event.target as HTMLElement | null)?.closest<HTMLElement>('a[data-tab-index]');
			if (!link) return;
			pointerId = event.pointerId;
			startX = event.clientX;
			startY = event.clientY;
			rects = [...node.querySelectorAll<HTMLElement>('a[data-tab-index]')].map((el) =>
				el.getBoundingClientRect()
			);
			slotWidth = rects[0]?.width ?? 0;
			baseX = Number(link.dataset.tabIndex ?? 0) * slotWidth;
			window.addEventListener('pointermove', onMove, { passive: true });
			window.addEventListener('pointerup', onEnd);
			window.addEventListener('pointercancel', onEnd);
			window.addEventListener('dragstart', stopDragStart, true);
		};

		node.addEventListener('pointerdown', onPointerDown);
		return {
			destroy() {
				node.removeEventListener('pointerdown', onPointerDown);
				reset();
			}
		};
	}

	function onTabLinkClick(event: MouseEvent) {
		if (!suppressTabClick) return;
		event.preventDefault();
		event.stopPropagation();
	}

	let navIndex = $state(0);
	let navMax = $state(0);
	let firstNavigation = true;
	const canGoBack = $derived(navIndex > 0);
	const canGoForward = $derived(navIndex < navMax);
	let scrolled = $state(false);
	let moreBelow = $state(false);
	let mainEl = $state<HTMLElement | null>(null);
	let contentEl = $state<HTMLElement | null>(null);
	let searchField = $state<{ focus: () => void } | null>(null);
	let sidebarOpen = $state(true);

	const isPlayer = $derived(page.url.pathname.startsWith('/player'));

	/* Sibling destinations: swapping between them is a tab change, not a
	   page-to-page journey; a snapshot cross-fade makes the content jiggle
	   because the old and new panels have different heights. */
	const primaryRoutes = new Set([
		'/',
		'/browse',
		'/search',
		'/library',
		'/settings',
		'/favourites',
		'/history'
	]);
	const onBrowse = $derived(page.url.pathname === '/browse');

	const sections = [
		{
			label: '发现',
			items: [
				{ href: resolve('/'), label: '首页', icon: House, path: '/' },
				{ href: resolve('/browse'), label: '浏览', icon: Compass, path: '/browse' },
				{ href: resolve('/search'), label: '搜索', icon: MagnifyingGlass, path: '/search' }
			]
		},
		{
			label: '片库',
			items: [
				{
					path: '/library?tab=favourites',
					label: '收藏',
					icon: Heart
				},
				{
					path: '/library?tab=history',
					label: '历史',
					icon: ClockCounterClockwise
				},
				{ path: '/library?tab=downloads', label: '下载', icon: DownloadSimple }
			]
		}
	] as const;

	const titles: Record<string, string> = {
		'/': '首页',
		'/browse': '浏览',
		'/search': '搜索',
		'/library': '片库',
		'/settings': '设置'
	};

	const pageTitle = $derived(titles[page.url.pathname] ?? 'NeoTV');
	const compactFound = $derived(
		compactTabs.findIndex((tab) =>
			tab.path === '/' ? page.url.pathname === '/' : page.url.pathname.startsWith(tab.path)
		)
	);
	const compactIndex = $derived(Math.max(0, compactFound));
	/* While scrubbing the pill follows the pointer, then settles on the target. */
	const pillIndex = $derived(scrubIndex ?? compactIndex);
	const pillVisible = $derived(scrubbing || compactFound >= 0);
	const pillX = $derived(scrubX ?? (slotWidth > 0 ? pillIndex * slotWidth : null));
	/* A touch device can ask for the desktop shell: a big tablet in landscape has
	   the room for a sidebar, and a few features (pinned browse filters) only
	   exist there. Off keeps the foldable rails. */
	const desktopShell = $derived(settingsStore.desktopLayout && !narrow);
	const rail = $derived(!narrow && touch && !desktopShell);
	const sidebar = $derived(!narrow && (!touch || desktopShell));

	/* Pages read this to decide whether an affordance has a home: the browse pin
	   writes into the sidebar, which the rail does not have. */
	$effect(() => {
		shellStore.set(narrow ? 'tabbar' : sidebar ? 'sidebar' : 'rail');
	});
	const activeLibraryTab = $derived(page.url.searchParams.get('tab') ?? 'favourites');
	/* 番剧 history resumes inside its own source panel (片库), not `/player`:
	   that page is the AppleCMS player, so the sidebar's 继续观看 skips it. */
	const resumeItem = $derived(historyStore.items.find((item) => item.source !== 'bangumi'));

	function isActive(item: { path: string }, currentPath: string): boolean {
		if (item.path === '/') return currentPath === '/';
		if (item.path.startsWith('/library')) {
			/* 收藏 / 历史 / 下载 are three tabs of one destination: a sidebar row is
			   lit by the tab it points at, never by the route alone. */
			const tab = new URLSearchParams(item.path.split('?')[1] ?? '').get('tab') ?? 'favourites';
			return currentPath === '/library' && activeLibraryTab === tab;
		}
		return currentPath === item.path || currentPath.startsWith(item.path + '/');
	}

	function openResume() {
		const item = resumeItem;
		if (!item) return;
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

	function submitSearch(query: string) {
		const trimmed = query.trim();
		if (!trimmed) return;
		goto(resolve(`/search?q=${encodeURIComponent(trimmed)}`));
	}

	function toggleSidebar() {
		sidebarOpen = !sidebarOpen;
		try {
			localStorage.setItem('sidebarOpen', String(sidebarOpen));
		} catch {
			/* storage unavailable */
		}
	}

	onMount(() => {
		/* Android publishes the real insets (status bar, cutout, navigation bar
		   and the system gesture strips) as CSS variables and pushes later
		   changes; every other platform is served by env() in layout.css. */
		const teardownInsets = initSystemInsets();
		const narrowQuery = window.matchMedia('(max-width: 47.99rem)');
		const touchQuery = window.matchMedia('(pointer: coarse)');
		const syncChrome = () => {
			narrow = narrowQuery.matches;
			touch = touchQuery.matches;
		};
		syncChrome();
		narrowQuery.addEventListener('change', syncChrome);
		touchQuery.addEventListener('change', syncChrome);
		if (isTauri()) {
			try {
				const os = platform();
				chromeLights = os === 'windows' || os === 'linux';
				desktopWindow = os !== 'android' && os !== 'ios';
			} catch {
				chromeLights = false;
				desktopWindow = false;
			}
			void applyWindowDecorations(settingsStore.useSystemDecorations);
		} else {
			// Browser preview: render the controls so the window chrome can be reviewed.
			chromeLights = true;
		}
		sidebarOpen = localStorage.getItem('sidebarOpen') !== 'false';
		void pinsStore.init();
		themeStore.init();
		systemPaletteStore.init();
		modalStore.init();
		modalStore.checkGstLibav();

		return () => {
			teardownInsets();
		};
	});

	/*
	 * Route transitions: the View Transitions API animates the content area
	 * only (root snapshots are disabled in CSS). Where it is missing, the
	 * WAAPI fallback below does the same fade.
	 */
	let viewTransitionActive = false;
	let sameSurfaceNavigation = false;

	onNavigate((navigation) => {
		viewTransitionActive = false;
		/* A surface that is morphing into the player owns the snapshot. */
		if (morphing()) return;
		sameSurfaceNavigation =
			navigation.from !== null && navigation.from.url.pathname === navigation.to?.url.pathname;
		/* Tab changes on one route (片库 收藏 ⇄ 历史) swap a list, not a page:
		   a full content cross-fade reads as a navigation that did not happen. */
		if (sameSurfaceNavigation) return;
		const fromPath = navigation.from?.url.pathname;
		const toPath = navigation.to?.url.pathname;
		if (fromPath && toPath && primaryRoutes.has(fromPath) && primaryRoutes.has(toPath)) return;
		/* Compact windows keep the live bottom tab bar, and touch tablets keep
		   the side rail, floating above the content. A content snapshot would
		   paint over either (and the tab pill is zoom-scaled), so cross-fade
		   with WAAPI instead of taking the chrome out of the live tree. */
		if (matchMedia('(max-width: 47.99rem)').matches || matchMedia('(pointer: coarse)').matches)
			return;
		if (typeof document.startViewTransition !== 'function') return;
		if (document.documentElement.dataset.perf === 'low') return;
		if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		viewTransitionActive = true;
		return new Promise<void>((resolve) => {
			document.startViewTransition(async () => {
				resolve();
				await navigation.complete;
			});
		});
	});

	afterNavigate((navigation) => {
		/* Shallow updates (filter chips rewriting the URL) are not navigations. */
		if (navigation.shallow) return;
		if (firstNavigation) {
			firstNavigation = false;
			const stored = Number(window.history.state?.nvi ?? 0);
			navIndex = Number.isFinite(stored) ? stored : 0;
			navMax = navIndex;
		} else if (navigation.type === 'popstate') {
			const stored = Number(window.history.state?.nvi ?? navIndex);
			if (Number.isFinite(stored)) navIndex = stored;
		} else {
			navIndex += 1;
			navMax = navIndex;
			try {
				window.history.replaceState({ ...window.history.state, nvi: navIndex }, '');
			} catch {
				/* history not writable */
			}
		}
		scrolled = false;
		mainEl?.scrollTo({ top: 0 });
		moreBelow = false;
		endScrub();
		if (!viewTransitionActive && !sameSurfaceNavigation && !morphing()) playEnter();
	});

	/* Cross-fade the content when the route changes; transform + opacity only. */
	function playEnter() {
		const el = contentEl;
		if (!el || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		el.animate(
			[
				{ opacity: 0, transform: 'translateY(5px)' },
				{ opacity: 1, transform: 'translateY(0)' }
			],
			{ duration: 240, easing: 'cubic-bezier(0.16, 1, 0.3, 1)' }
		);
	}

	/* Optional platform palette: re-derive when the wallpaper scheme, the OS
	   highlight colour or the theme changes. */
	$effect(() => {
		void themeStore.resolved;
		void settingsStore.followSystemAccent;
		void systemPaletteStore.full;
		void systemPaletteStore.accent;
		systemPaletteStore.apply();
	});

	/* Status/navigation bar icons follow the app theme, which can override the
	   system setting; the host only knows the OS preference. */
	$effect(() => {
		setSystemBarAppearance(themeStore.resolved === 'dark');
	});

	$effect(() => {
		if (page.url.pathname === '/search') {
			const q = page.url.searchParams.get('q');
			if (q !== null) searchValue = q;
		}
	});
</script>

<svelte:head>
	<link rel="icon" type="image/svg+xml" href="/app-icon.svg" />
	<link rel="shortcut icon" type="image/svg+xml" href="/app-icon.svg" />
</svelte:head>

<svelte:window
	onkeydown={(event) => {
		if ((event.metaKey || event.ctrlKey) && event.key === ',') {
			event.preventDefault();
			goto(resolve('/settings'));
		}
		if ((event.metaKey || event.ctrlKey) && event.key === 'f') {
			event.preventDefault();
			searchField?.focus();
		}
	}}
/>

<a
	href="#main-content"
	class="sr-only z-100 rounded-control bg-label px-3 py-1.5 text-caption font-medium text-bg focus:not-sr-only focus:fixed focus:top-2 focus:left-1/2 focus:-translate-x-1/2"
>
	跳到主要内容
</a>

{#if isPlayer}
	<main id="main-content" class="h-[var(--app-h)] bg-black">
		{@render children()}
	</main>
{:else}
	<div class="flex h-[var(--app-h)] overflow-hidden bg-bg {sidebar ? 'gap-2' : 'gap-0'}">
		<!-- Sidebar: window material with the traffic lights. -->
		<aside
			class="material-sidebar relative z-40 m-2 mr-0 flex shrink-0 flex-col overflow-hidden rounded-[18px] transition-[width,margin,opacity] duration-(--dur-3) ease-(--ease-standard)"
			style="width: {sidebar && sidebarOpen ? '14.5rem' : '0rem'}; margin-inline-end: {sidebar &&
			sidebarOpen
				? '0rem'
				: '-0.5rem'}; opacity: {sidebar && sidebarOpen ? 1 : 0};"
			aria-label="主导航"
			aria-hidden={!sidebar || !sidebarOpen}
			inert={!sidebar || !sidebarOpen}
			data-tauri-drag-region={dragRegion ? 'deep' : undefined}
		>
			<div
				class="flex shrink-0 items-center px-4"
				style="height: {showTrafficLights ? '44px' : '10px'}"
			>
				{#if showTrafficLights}
					<div>
						<TrafficLights />
					</div>
				{/if}
			</div>

			<nav class="min-h-0 flex-1 overflow-y-auto px-2.5 pt-1 pb-3">
				{#each sections as section (section.label)}
					<div class="mb-4">
						<p class="mb-1 px-2 text-[11px] font-semibold text-label-3">{section.label}</p>
						<ul class="space-y-px">
							{#each section.items as item (item.path)}
								{@const active = isActive(item, page.url.pathname)}
								{@const href = resolve(item.path)}
								<li>
									<a
										{href}
										aria-current={active ? 'page' : undefined}
										class="group flex h-8 items-center gap-2 rounded-[9px] px-2.5 text-[13px] transition-colors
											{active
											? 'bg-accent/16 font-medium text-accent-text'
											: 'text-label-2 hover:bg-fill hover:text-label'}"
									>
										<item.icon
											size={16}
											weight={active ? 'fill' : 'regular'}
											class="shrink-0 {active
												? 'text-label'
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
						<p class="mb-1 px-2 text-[11px] font-semibold text-label-3">筛选</p>
						<ul class="space-y-px">
							{#each pinsStore.items as pin (pin.id)}
								{@const active =
									page.url.pathname === '/browse' && page.url.searchParams.toString() === pin.query}
								<li class="group/pin relative">
									<a
										href="{resolve('/browse')}?{pin.query}"
										aria-current={active ? 'page' : undefined}
										class="flex h-8 items-center gap-2 rounded-[9px] pr-7 pl-2.5 text-[13px] transition-colors
											{active
											? 'bg-accent/16 font-medium text-accent-text'
											: 'text-label-2 hover:bg-fill hover:text-label'}"
									>
										<FunnelSimple
											size={16}
											weight={active ? 'fill' : 'regular'}
											class="shrink-0 {active
												? 'text-label'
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
										class="press absolute top-1/2 right-1 grid size-6 -translate-y-1/2 place-items-center rounded-[6px] text-label-3 opacity-0 transition-opacity group-focus-within/pin:opacity-100 group-hover/pin:opacity-100 hover:bg-fill-2 hover:text-label"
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
						class="group flex w-full items-center gap-2 rounded-[12px] border border-sep/60 bg-fill/40 p-2 text-left transition-colors hover:bg-fill"
						title={resumeItem.title}
					>
						<div class="aspect-2/3 w-7 shrink-0 overflow-hidden rounded-[3px] bg-fill-2">
							<CachedImage
								src={resumeItem.cover ?? ''}
								alt=""
								class="size-full object-cover"
								referer="https://movie.douban.com/"
							/>
						</div>
						<div class="min-w-0 flex-1">
							<p class="text-[10px] text-label-3">继续观看</p>
							<p class="truncate text-[11px] font-medium text-label">{resumeItem.title}</p>
						</div>
						<Play size={11} weight="fill" class="shrink-0 text-label-3" aria-hidden="true" />
					</button>
				{/if}

				<a
					href={resolve('/settings')}
					aria-current={page.url.pathname === '/settings' ? 'page' : undefined}
					class="group flex h-8 items-center gap-2 rounded-[9px] px-2.5 text-[13px] transition-colors
						{page.url.pathname === '/settings'
						? 'bg-accent/16 font-medium text-accent-text'
						: 'text-label-2 hover:bg-fill hover:text-label'}"
				>
					<GearSix
						size={16}
						weight={page.url.pathname === '/settings' ? 'fill' : 'regular'}
						class={page.url.pathname === '/settings'
							? 'text-accent'
							: 'text-label-3 group-hover:text-label-2'}
						aria-hidden="true"
					/>
					设置
				</a>
			</div>
		</aside>

		<div class="relative flex min-w-0 flex-1 flex-col">
			<!--
				Scroll-edge veil behind the floating toolbar. It spans the status bar and
				the cutout as well, so the frost starts at the physical top of the window
				instead of at the bottom of the status bar.
			-->
			<div class="top-fade" data-visible={scrolled} aria-hidden="true"></div>

			<!-- Toolbar floats over the scroll view with a scroll-edge fade. -->
			<header
				class="absolute inset-x-0 z-30 flex h-14 items-center gap-2.5"
				style="top: var(--safe-top); padding-left: max(0.5rem, var(--safe-left), var(--corner-safe)); padding-right: max(0.5rem, var(--safe-right), var(--corner-safe));"
				data-scrolled={scrolled}
				role="toolbar"
				tabindex="-1"
				aria-label="工具栏"
				data-tauri-drag-region={dragRegion ? 'deep' : undefined}
			>
				<div class="flex items-center gap-2">
					<button
						type="button"
						aria-label={sidebarOpen ? '隐藏边栏' : '显示边栏'}
						aria-pressed={sidebarOpen}
						title={sidebarOpen ? '隐藏边栏' : '显示边栏'}
						onclick={toggleSidebar}
						class="press glass size-7 place-items-center rounded-full text-label-2 hover:text-label {sidebar
							? 'grid'
							: 'hidden'}"
					>
						<SidebarSimple size={16} aria-hidden="true" />
					</button>
					<!-- The rail owns back/forward on touch tablets; this capsule would only
					     sit underneath it. -->
					<div
						class="glass hidden h-7 items-stretch overflow-hidden rounded-full {rail
							? 'hidden'
							: 'lg:flex'}"
					>
						<button
							type="button"
							aria-label="返回"
							disabled={!canGoBack}
							onclick={() => history.back()}
							class="grid w-7 place-items-center text-label-2 transition-colors hover:bg-fill-2 disabled:opacity-30"
						>
							<CaretLeft size={13} weight="bold" aria-hidden="true" />
						</button>
						<span class="my-1 w-px bg-sep" aria-hidden="true"></span>
						<button
							type="button"
							aria-label="前进"
							disabled={!canGoForward}
							onclick={() => history.forward()}
							class="grid w-7 place-items-center text-label-2 transition-colors hover:bg-fill-2 disabled:opacity-30"
						>
							<CaretLeft size={13} weight="bold" class="rotate-180" aria-hidden="true" />
						</button>
					</div>
				</div>

				<span class="pointer-events-none absolute left-1/2 hidden -translate-x-1/2 md:block">
					<span
						class="glass inline-flex h-7 items-center rounded-full px-3 text-[13px] font-semibold text-label transition-opacity duration-(--dur-2) {scrolled
							? 'opacity-100'
							: 'opacity-0'}"
					>
						{pageTitle}
					</span>
				</span>

				<div class="ml-auto flex items-center gap-1.5">
					<SearchField
						class="w-[190px] {rail ? 'hidden' : 'hidden md:flex'}"
						bind:this={searchField}
						bind:value={searchValue}
						placeholder="搜索"
						onsubmit={submitSearch}
					/>
					<button
						type="button"
						aria-label="设置"
						aria-current={page.url.pathname === '/settings' ? 'page' : undefined}
						onclick={() => goto(resolve('/settings'))}
						class="tap press glass grid size-9 place-items-center rounded-full transition-colors lg:size-7 {rail
							? 'hidden'
							: ''} {page.url.pathname === '/settings'
							? 'text-label'
							: 'text-label-2 hover:text-label'}"
					>
						<GearSix size={18} weight="bold" class="lg:size-4" aria-hidden="true" />
					</button>
				</div>
			</header>

			<main
				id="main-content"
				bind:this={mainEl}
				onscroll={(event) => {
					const el = event.currentTarget;
					scrolled = el.scrollTop > 2;
					moreBelow = el.scrollTop + el.clientHeight < el.scrollHeight - 24;
				}}
				class="h-full overflow-y-auto overscroll-contain"
			>
				<div
					bind:this={contentEl}
					class="app-content min-h-full transition-[padding] duration-(--dur-3) ease-(--ease-standard)"
					style="padding-top: calc(3.5rem + var(--safe-top)); padding-left: {rail
						? 'calc(var(--chrome-edge) + var(--rail-w))'
						: '0'}; padding-right: {rail
						? 'max(var(--safe-right), var(--danger-side))'
						: '0'}; padding-bottom: {rail || sidebar
						? 'calc(1.5rem + var(--danger-bottom))'
						: 'calc(6rem + var(--danger-bottom))'};"
				>
					{@render children()}
				</div>
			</main>

			<div
				class="edge-fade edge-fade-b inset-x-0 bottom-0 h-24 {onBrowse && !rail && !sidebar
					? 'edge-fade-deep'
					: ''}"
				style="--edge-color: var(--bg)"
				data-visible={moreBelow && !isPlayer}
				aria-hidden="true"
			></div>
		</div>

		<!-- Phones: the capsule tab bar, selectable by dragging the pill. -->
		<!--
			It sits above the navigation bar and the home swipe strip, and stays
			clear of the back swipe strips at the vertical edges, so a scrub never
			turns into a system gesture.
		-->
		<nav
			class="app-tabbar glass-strong fixed inset-x-0 bottom-0 z-40 mx-auto flex touch-none items-stretch rounded-full p-1.5 transition-[translate,opacity] duration-(--dur-3) ease-(--ease-standard) select-none {rail ||
			sidebar
				? 'pointer-events-none translate-y-[150%] opacity-0'
				: 'translate-y-0 opacity-100'} {scrubbing ? 'cursor-grabbing' : 'cursor-grab'}"
			style="width: min(34rem, calc(100% - 1.5rem - var(--danger-side) * 2)); margin-bottom: var(--chrome-bottom);"
			use:tabScrub
			aria-label="主导航，可拖动选中"
			aria-hidden={rail || sidebar}
			inert={rail || sidebar}
		>
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-y-1.5 left-1.5 rounded-full bg-fill-3 opacity-{pillVisible
					? '100'
					: '0'} shadow-[0_1px_3px_rgba(0,0,0,0.22),inset_0_1px_0_rgba(255,255,255,0.18)] {scrubbing
					? 'duration-0'
					: 'transition-transform duration-(--dur-4) ease-(--ease-spring)'}"
				style="width: calc((100% - 0.75rem) / {compactTabs.length}); transform: translateX({pillX !==
				null
					? `calc(${pillX}px / var(--ui-scale, 1))`
					: `${pillIndex * 100}%`});"
			></span>
			{#each compactTabs as tab, index (tab.path)}
				{@const active =
					tab.path === '/' ? page.url.pathname === '/' : page.url.pathname.startsWith(tab.path)}
				{@const under = scrubbing && scrubIndex === index}
				{@const highlight = scrubbing ? under : active}
				<a
					href={resolve(tab.path)}
					draggable="false"
					data-tab-index={index}
					ondragstart={(event) => event.preventDefault()}
					onclick={onTabLinkClick}
					aria-current={active ? 'page' : undefined}
					class="press relative z-10 flex min-h-12 min-w-0 flex-1 flex-col items-center justify-center gap-[3px] rounded-full px-2 py-1 leading-none transition-colors duration-(--dur-2)
						{highlight ? 'text-label' : 'text-label-2 hover:text-label'}"
				>
					<tab.icon
						size={20}
						weight={active ? 'fill' : 'regular'}
						class="transition-[scale] duration-(--dur-4) ease-(--ease-spring) {highlight
							? 'scale-110 text-accent'
							: 'scale-100'}"
						aria-hidden="true"
					/>
					<span class="text-[10px] leading-[11px] font-medium">{tab.label}</span>
				</a>
			{/each}
		</nav>

		<!--
			Touch tablets: the control column from a folded-open device. Actions sit
			at the top left, the destination rail at the bottom left, and the content
			owns the rest of the column.
		-->
		<div
			class="fixed z-40 flex flex-col items-center transition-[translate,opacity] duration-(--dur-3) ease-(--ease-standard) {rail
				? 'translate-x-0 opacity-100'
				: 'pointer-events-none -translate-x-[130%] opacity-0'}"
			style="top: max(0.5rem, var(--safe-top), var(--corner-safe)); left: var(--chrome-edge);"
			aria-hidden={!rail}
			inert={!rail}
		>
			<div
				class="glass flex flex-col items-center gap-0.5 rounded-full p-1.5"
				style="width: var(--rail-w)"
			>
				<a
					href={resolve('/search')}
					aria-label="搜索"
					aria-current={railSearchActive ? 'page' : undefined}
					class="press grid size-11 place-items-center rounded-full transition-colors duration-(--dur-2) {railSearchActive
						? 'bg-accent/16 text-accent-text'
						: 'text-label-2 hover:bg-fill hover:text-label'}"
				>
					<MagnifyingGlass
						size={19}
						weight={railSearchActive ? 'fill' : 'regular'}
						aria-hidden="true"
					/>
				</a>
				<a
					href={resolve('/settings')}
					aria-label="设置"
					aria-current={page.url.pathname === '/settings' ? 'page' : undefined}
					class="press grid size-11 place-items-center rounded-full transition-colors duration-(--dur-2) {page
						.url.pathname === '/settings'
						? 'bg-accent/16 text-accent-text'
						: 'text-label-2 hover:bg-fill hover:text-label'}"
				>
					<GearSix
						size={19}
						weight={page.url.pathname === '/settings' ? 'fill' : 'regular'}
						aria-hidden="true"
					/>
				</a>
			</div>
		</div>

		<nav
			class="glass fixed z-40 flex flex-col items-center gap-0.5 rounded-full p-1.5 transition-[translate,opacity] duration-(--dur-3) ease-(--ease-standard) {rail
				? 'translate-x-0 opacity-100'
				: 'pointer-events-none -translate-x-[130%] opacity-0'}"
			style="bottom: max(0.5rem, var(--safe-bottom), var(--corner-safe)); left: var(--chrome-edge); width: var(--rail-w);"
			aria-label="主导航"
			aria-hidden={!rail}
			inert={!rail}
		>
			<!-- The selection pill slides between destinations like the tab bar's did. -->
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-x-1.5 top-1.5 h-11 rounded-full bg-fill-3 shadow-[0_1px_3px_rgba(0,0,0,0.22),inset_0_1px_0_rgba(255,255,255,0.18)] transition-[transform,opacity] duration-(--dur-4) ease-(--ease-spring)"
				style="transform: translateY(calc({Math.max(
					0,
					railIndex
				)} * (2.75rem + 0.125rem))); opacity: {railIndex < 0 ? 0 : 1};"
			></span>
			{#each railTabs as tab (tab.path)}
				{@const active =
					tab.path === '/' ? page.url.pathname === '/' : page.url.pathname.startsWith(tab.path)}
				<a
					href={resolve(tab.path)}
					aria-label={tab.label}
					aria-current={active ? 'page' : undefined}
					class="press relative z-10 grid size-11 place-items-center rounded-full transition-colors duration-(--dur-2) {active
						? 'text-accent-text'
						: 'text-label-2 hover:text-label'}"
				>
					<tab.icon
						size={20}
						weight={active ? 'fill' : 'regular'}
						class="transition-[scale] duration-(--dur-4) ease-(--ease-spring) {active
							? 'scale-110'
							: 'scale-100'}"
						aria-hidden="true"
					/>
				</a>
			{/each}
		</nav>
	</div>
{/if}

<Sonner />
<Modal />
