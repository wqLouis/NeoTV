<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto, afterNavigate } from '$app/navigation';
	import { House, Compass, MagnifyingGlass, Heart, GearSix } from 'phosphor-svelte';

	let {
		showTabBar,
		showRail
	}: {
		showTabBar: boolean;
		showRail: boolean;
	} = $props();

	const compactTabs = [
		{ path: '/', label: '首页', icon: House },
		{ path: '/browse', label: '浏览', icon: Compass },
		{ path: '/search', label: '搜索', icon: MagnifyingGlass },
		{ path: '/library', label: '片库', icon: Heart }
	] as const;

	const railTabs = [
		{ path: '/', label: '首页', icon: House },
		{ path: '/browse', label: '浏览', icon: Compass },
		{ path: '/library', label: '片库', icon: Heart }
	] as const;

	function matchRoute(tabPath: string, pathname: string): boolean {
		return tabPath === '/' ? pathname === '/' : pathname.startsWith(tabPath);
	}

	let scrubX = $state<number | null>(null);
	let scrubIndex = $state<number | null>(null);
	let scrubbing = $state(false);
	let slotWidth = $state(0);
	let suppressTabClick = false;

	function endScrub() {
		scrubX = null;
		scrubIndex = null;
		scrubbing = false;
		slotWidth = 0;
	}

	afterNavigate(() => {
		endScrub();
	});

	const compactFound = $derived(
		compactTabs.findIndex((tab) => matchRoute(tab.path, page.url.pathname))
	);
	const compactIndex = $derived(Math.max(0, compactFound));
	const pillIndex = $derived(scrubIndex ?? compactIndex);
	const pillVisible = $derived(scrubbing || compactFound >= 0);
	const pillX = $derived(scrubX ?? (slotWidth > 0 ? pillIndex * slotWidth : null));

	const railIndex = $derived(railTabs.findIndex((tab) => matchRoute(tab.path, page.url.pathname)));
	const railSearchActive = $derived(page.url.pathname === '/search');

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
			scrubbing = false;
			scrubX = (target ?? compactIndex) * slotWidth;
			if (!tab || target === compactIndex) {
				endScrub();
				return;
			}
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
</script>

<!-- Phones: bottom capsule tab bar, selectable by tapping or dragging the pill -->
<nav
	class="app-tabbar glass-strong fixed inset-x-0 bottom-0 z-40 mx-auto flex touch-none items-stretch rounded-full p-1.5 transition-[translate,opacity] duration-(--dur-3) ease-(--ease-standard) select-none {showTabBar
		? 'translate-y-0 opacity-100'
		: 'pointer-events-none translate-y-[150%] opacity-0'} {scrubbing
		? 'cursor-grabbing'
		: 'cursor-grab'}"
	style="width: min(34rem, calc(100% - 1.5rem - var(--danger-side) * 2)); margin-bottom: var(--chrome-bottom);"
	use:tabScrub
	aria-label="主导航，可拖动选中"
	aria-hidden={!showTabBar}
	inert={!showTabBar}
>
	<span
		aria-hidden="true"
		class="pointer-events-none absolute inset-y-1.5 left-1.5 rounded-full bg-fill-3 shadow-[0_1px_3px_rgba(0,0,0,0.22),inset_0_1px_0_rgba(255,255,255,0.18)] {pillVisible
			? 'opacity-100'
			: 'opacity-0'} {scrubbing
			? 'duration-0'
			: 'transition-transform duration-(--dur-3) ease-(--ease-standard)'}"
		style="width: calc((100% - 0.75rem) / {compactTabs.length}); transform: translateX({pillX !==
		null
			? `calc(${pillX}px / var(--ui-scale, 1))`
			: `${pillIndex * 100}%`});"
	></span>
	{#each compactTabs as tab, index (tab.path)}
		{@const active = matchRoute(tab.path, page.url.pathname)}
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
				class="transition-[scale] duration-(--dur-3) ease-(--ease-standard) {highlight
					? 'scale-105 text-accent-text'
					: 'scale-100'}"
				aria-hidden="true"
			/>
			<span class="text-caption-2 leading-tight font-medium">{tab.label}</span>
		</a>
	{/each}
</nav>

<!-- Touch tablets: top-left utility capsule + bottom-left navigation rail -->
<div
	class="fixed z-40 flex flex-col items-center transition-[translate,opacity] duration-(--dur-3) ease-(--ease-standard) {showRail
		? 'translate-x-0 opacity-100'
		: 'pointer-events-none -translate-x-[130%] opacity-0'}"
	style="top: max(0.5rem, var(--safe-top), var(--corner-safe)); left: var(--chrome-edge);"
	aria-hidden={!showRail}
	inert={!showRail}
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
	class="glass fixed z-40 flex flex-col items-center gap-0.5 rounded-full p-1.5 transition-[translate,opacity] duration-(--dur-3) ease-(--ease-standard) {showRail
		? 'translate-x-0 opacity-100'
		: 'pointer-events-none -translate-x-[130%] opacity-0'}"
	style="bottom: max(0.5rem, var(--safe-bottom), var(--corner-safe)); left: var(--chrome-edge); width: var(--rail-w);"
	aria-label="主导航"
	aria-hidden={!showRail}
	inert={!showRail}
>
	<span
		aria-hidden="true"
		class="pointer-events-none absolute inset-x-1.5 top-1.5 h-11 rounded-full bg-fill-3 shadow-[0_1px_3px_rgba(0,0,0,0.22),inset_0_1px_0_rgba(255,255,255,0.18)] transition-[transform,opacity] duration-(--dur-3) ease-(--ease-standard)"
		style="transform: translateY(calc({Math.max(
			0,
			railIndex
		)} * (2.75rem + 0.125rem))); opacity: {railIndex < 0 ? 0 : 1};"
	></span>
	{#each railTabs as tab (tab.path)}
		{@const active = matchRoute(tab.path, page.url.pathname)}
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
				class="transition-[scale] duration-(--dur-3) ease-(--ease-standard) {active
					? 'scale-105'
					: 'scale-100'}"
				aria-hidden="true"
			/>
		</a>
	{/each}
</nav>
