<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto, afterNavigate, onNavigate } from '$app/navigation';
	import { morphing } from '#lib/utils/morph';
	import { onMount } from 'svelte';
	import { GearSix, CaretLeft, SidebarSimple } from 'phosphor-svelte';
	import Sonner from '#lib/components/ui/sonner/sonner.svelte';
	import Modal from '#lib/components/Modal.svelte';
	import DownloadSheet from '#lib/components/DownloadSheet.svelte';
	import AppSidebar from '#lib/components/shell/AppSidebar.svelte';
	import CompactNav from '#lib/components/shell/CompactNav.svelte';
	import SearchField from '#lib/ui/SearchField.svelte';
	import { themeStore } from '#lib/stores/theme.svelte';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { pinsStore } from '#lib/stores/pins.svelte';
	import { shellStore } from '#lib/stores/shell.svelte';
	import { systemPaletteStore } from '#lib/stores/palette.svelte';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { applyWindowDecorations } from '#lib/utils/window-chrome';
	import { initSystemInsets, setSystemBarAppearance } from '#lib/utils/system-insets';
	import { modalStore } from '#lib/stores/modal.svelte';
	import { platform } from '@tauri-apps/plugin-os';
	import { isTauri } from '@tauri-apps/api/core';
	import './layout.css';

	let { children } = $props();

	let chromeLights = $state(false);
	let desktopWindow = $state(false);
	const showTrafficLights = $derived(chromeLights && !settingsStore.useSystemDecorations);
	const dragRegion = $derived(desktopWindow && !settingsStore.useSystemDecorations);

	let searchValue = $state('');
	let narrow = $state(true);
	let touch = $state(false);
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
	const onBrowse = $derived(page.url.pathname === '/browse');
	const primaryRoutes = new Set([
		'/',
		'/browse',
		'/search',
		'/library',
		'/settings',
		'/favourites',
		'/history'
	]);

	const desktopShell = $derived(settingsStore.desktopLayout && !narrow);
	const rail = $derived(!narrow && touch && !desktopShell);
	const sidebar = $derived(!narrow && (!touch || desktopShell));

	$effect(() => {
		shellStore.set(narrow ? 'tabbar' : sidebar ? 'sidebar' : 'rail');
	});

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
		if (isTauri()) {
			void downloadsStore.ensureLoaded();
		}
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
			chromeLights = true;
		}
		sidebarOpen = localStorage.getItem('sidebarOpen') !== 'false';
		void pinsStore.init();
		themeStore.init();
		systemPaletteStore.init();
		modalStore.init();
		modalStore.checkGstLibav();

		return () => {
			narrowQuery.removeEventListener('change', syncChrome);
			touchQuery.removeEventListener('change', syncChrome);
			teardownInsets();
		};
	});

	let viewTransitionActive = false;
	let sameSurfaceNavigation = false;

	onNavigate((navigation) => {
		viewTransitionActive = false;
		if (morphing()) return;
		sameSurfaceNavigation =
			navigation.from !== null && navigation.from.url.pathname === navigation.to?.url.pathname;
		if (sameSurfaceNavigation) return;
		const fromPath = navigation.from?.url.pathname;
		const toPath = navigation.to?.url.pathname;
		if (fromPath && toPath && primaryRoutes.has(fromPath) && primaryRoutes.has(toPath)) return;
		if (matchMedia('(max-width: 47.99rem)').matches || matchMedia('(pointer: coarse)').matches)
			return;
		if (typeof document.startViewTransition !== 'function') return;
		if (document.documentElement.dataset.perf === 'low') return;
		if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		viewTransitionActive = true;
		return new Promise<void>((resolveTransition) => {
			document.startViewTransition(async () => {
				resolveTransition();
				await navigation.complete;
			});
		});
	});

	afterNavigate((navigation) => {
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
		if (!viewTransitionActive && !sameSurfaceNavigation && !morphing()) playEnter();
	});

	function playEnter() {
		const el = contentEl;
		if (!el || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		el.animate(
			[
				{ opacity: 0, transform: 'translateY(5px)' },
				{ opacity: 1, transform: 'translateY(0)' }
			],
			{ duration: 220, easing: 'cubic-bezier(0.16, 1, 0.3, 1)' }
		);
	}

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
		<AppSidebar open={sidebar && sidebarOpen} {showTrafficLights} {dragRegion} />

		<div class="relative flex min-w-0 flex-1 flex-col">
			<div class="top-fade" data-visible={scrolled} aria-hidden="true"></div>

			<header
				class="absolute inset-x-0 z-30 flex h-14 items-center gap-2.5"
				style="top: var(--safe-top); padding-left: max(0.5rem, var(--safe-left), var(--corner-safe)); padding-right: max(0.5rem, var(--safe-right), var(--corner-safe));"
				data-scrolled={scrolled}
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
				class="scrollbar-visible h-full overflow-y-auto overscroll-contain"
				style="scroll-padding-top: calc(3.75rem + var(--safe-top));"
			>
				<div
					bind:this={contentEl}
					class="app-content min-h-full"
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

		<CompactNav showTabBar={!rail && !sidebar} showRail={rail} />
	</div>
{/if}

<Sonner />
<Modal />
<DownloadSheet />

<style>
	.top-fade {
		position: absolute;
		inset: 0 0 auto;
		z-index: 6;
		pointer-events: none;
		height: calc(var(--safe-top) + 4.5rem);
		background: linear-gradient(
			to bottom,
			color-mix(in srgb, var(--bg) 46%, transparent) 0,
			color-mix(in srgb, var(--bg) 26%, transparent) calc(var(--safe-top) + 1.75rem),
			transparent 100%
		);
		opacity: 0;
		transition: opacity var(--dur-3) var(--ease-out);
	}

	.top-fade::before {
		content: '';
		position: absolute;
		inset: 0;
		-webkit-backdrop-filter: blur(5px) saturate(110%);
		backdrop-filter: blur(5px) saturate(110%);
		-webkit-mask-image: linear-gradient(
			to bottom,
			black calc(var(--safe-top) + 0.25rem),
			transparent
		);
		mask-image: linear-gradient(to bottom, black calc(var(--safe-top) + 0.25rem), transparent);
	}

	.top-fade[data-visible='true'] {
		opacity: 1;
	}

	:global([data-perf='low']) .top-fade {
		height: calc(var(--safe-top) + 5.75rem);
		background: linear-gradient(
			to bottom,
			var(--bg) 0,
			var(--bg) calc(var(--safe-top) + 0.75rem),
			color-mix(in srgb, var(--bg) 72%, transparent) calc(var(--safe-top) + 2.5rem),
			color-mix(in srgb, var(--bg) 24%, transparent) calc(var(--safe-top) + 4.25rem),
			transparent 100%
		);
	}

	:global([data-perf='low']) .top-fade::before {
		display: none;
	}
</style>
