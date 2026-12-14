<script lang="ts">
	import { Check } from 'phosphor-svelte';
	import { getUiScale } from '#lib/utils/ui-scale';
	import { placePopup } from './popover-placement';
	import type { MenuItem } from './menu-types';

	let {
		open = $bindable(false),
		x = 0,
		y = 0,
		items,
		onclose,
		flipY,
		minWidth = 12
	}: {
		open?: boolean;
		x?: number;
		y?: number;
		items: MenuItem[];
		onclose?: () => void;
		flipY?: number;
		minWidth?: number;
	} = $props();

	const uid = $props.id();
	let popoverEl = $state<HTMLDivElement | null>(null);
	let activeIndex = $state(-1);
	let returnFocusTo = $state<HTMLElement | null>(null);

	const enabled = $derived(
		items.map((item, index) => ({ item, index })).filter(({ item }) => !item.disabled)
	);

	function close() {
		if (!open) return;
		open = false;
		onclose?.();
		returnFocusTo?.focus({ preventScroll: true });
		returnFocusTo = null;
	}

	$effect(() => {
		const shouldOpen = open;
		const el = popoverEl;
		if (!el) return;
		if (shouldOpen) {
			if (!el.matches(':popover-open')) {
				returnFocusTo = document.activeElement as HTMLElement | null;
				el.showPopover();
			}
			activeIndex = -1;
			const scale = getUiScale();
			placePopup(el, {
				x: x / scale,
				y: y / scale,
				flipY: (flipY ?? y) / scale,
				align: 'right'
			});
			el.focus({ preventScroll: true });
		} else if (el.matches(':popover-open')) {
			el.hidePopover();
		}
	});

	/*
	 * Context menus open on mousedown/contextmenu before the button is released.
	 * `popover="auto"` light-dismisses on that pointerup; `popover="manual"`
	 * with a `pointerdown` outside-listener keeps the menu open until the next
	 * interaction.
	 */
	$effect(() => {
		if (!open) return;
		const onPointerDown = (event: PointerEvent) => {
			if (popoverEl && !popoverEl.contains(event.target as Node)) close();
		};
		const onKeyDown = (event: KeyboardEvent) => handleKeydown(event);
		document.addEventListener('pointerdown', onPointerDown, true);
		document.addEventListener('keydown', onKeyDown);
		return () => {
			document.removeEventListener('pointerdown', onPointerDown, true);
			document.removeEventListener('keydown', onKeyDown);
		};
	});

	function choose(item: MenuItem) {
		if (item.disabled) return;
		close();
		item.onSelect?.();
	}

	function focusIndex(nextIndex: number) {
		activeIndex = nextIndex;
		popoverEl
			?.querySelector<HTMLElement>(`#${CSS.escape(`${uid}-item-${nextIndex}`)}`)
			?.scrollIntoView({ block: 'nearest' });
	}

	function move(direction: 1 | -1) {
		if (enabled.length === 0) return;
		const current = enabled.findIndex(({ index }) => index === activeIndex);
		const next = (current + direction + enabled.length) % enabled.length;
		focusIndex(enabled[next].index);
	}

	function handleKeydown(event: KeyboardEvent) {
		switch (event.key) {
			case 'ArrowDown':
				event.preventDefault();
				move(1);
				break;
			case 'ArrowUp':
				event.preventDefault();
				move(-1);
				break;
			case 'Home':
				event.preventDefault();
				if (enabled[0]) focusIndex(enabled[0].index);
				break;
			case 'End':
				event.preventDefault();
				if (enabled.length > 0) focusIndex(enabled[enabled.length - 1].index);
				break;
			case 'Escape':
				event.preventDefault();
				event.stopPropagation();
				close();
				break;
			case 'Tab':
				close();
				break;
			case 'Enter':
			case ' ': {
				const item = items[activeIndex];
				if (item) {
					event.preventDefault();
					choose(item);
				}
				break;
			}
		}
	}
</script>

<div
	bind:this={popoverEl}
	popover="manual"
	role="menu"
	tabindex="-1"
	data-menu
	data-state={open ? 'open' : 'closed'}
	aria-label="操作菜单"
	aria-activedescendant={activeIndex >= 0 ? `${uid}-item-${activeIndex}` : undefined}
	class="custom-scroll m-0 max-h-[min(70dvh,30rem)] overflow-y-auto rounded-tile border border-sep bg-elev/95 p-1.5 text-label shadow-menu backdrop-blur-xl"
	style="position: fixed; inset: auto; min-width: {minWidth}rem;"
>
	{#each items as item, index (item.id)}
		{#if item.heading}
			<p class="px-2 pt-1.5 pb-1 text-caption font-semibold text-label-3">{item.heading}</p>
		{/if}
		{#if item.separatorBefore}
			<div class="mx-2 my-1 h-px bg-sep" role="separator"></div>
		{/if}
		<button
			type="button"
			id="{uid}-item-{index}"
			role={item.checked === undefined ? 'menuitem' : 'menuitemradio'}
			tabindex="-1"
			disabled={item.disabled}
			aria-checked={item.checked}
			class="flex h-8 w-full items-center gap-2 rounded-control px-2.5 text-left text-body transition-colors duration-(--dur-1) outline-none pointer-coarse:h-11
				{activeIndex === index && !item.disabled
				? item.danger
					? 'bg-bad text-white'
					: 'bg-accent text-accent-label'
				: item.danger
					? 'text-bad-text'
					: 'text-label'} disabled:opacity-35"
			onpointerenter={() => (activeIndex = index)}
			onpointermove={() => (activeIndex = index)}
			onclick={() => choose(item)}
		>
			<span class="grid size-3.5 shrink-0 place-items-center">
				{#if item.checked}
					<Check size={11} weight="bold" aria-hidden="true" />
				{/if}
			</span>
			{#if item.icon}
				<item.icon size={14} class="shrink-0 opacity-85" aria-hidden="true" />
			{/if}
			<span class="flex-1 truncate">{item.label}</span>
			{#if item.shortcut}
				<span
					class="tnum text-footnote {activeIndex === index && !item.disabled
						? 'opacity-75'
						: 'text-label-3'}"
				>
					{item.shortcut}
				</span>
			{/if}
		</button>
	{/each}
</div>
