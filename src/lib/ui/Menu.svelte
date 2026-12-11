<script lang="ts">
	import { Check } from 'phosphor-svelte';
	import { getUiScale } from '#lib/utils/ui-scale';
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

	let popoverEl = $state<HTMLDivElement | null>(null);
	let activeIndex = $state(-1);
	let flipped = $state(false);
	let returnFocusTo = $state<HTMLElement | null>(null);

	const enabled = $derived(
		items.map((item, index) => ({ item, index })).filter(({ item }) => !item.disabled)
	);

	function place() {
		const el = popoverEl;
		if (!el) return;
		el.style.left = '0px';
		el.style.top = '0px';
		/* offset* is layout size; getBoundingClientRect() includes the entry scale. */
		const width = el.offsetWidth;
		const height = el.offsetHeight;
		const margin = 8;
		/* Anchor coordinates arrive in visual px; popover left/top is layout px. */
		const scale = getUiScale();
		const viewportW = window.innerWidth / scale;
		const viewportH = window.innerHeight / scale;
		const anchorX = x / scale;
		const anchorY = y / scale;
		const anchorTop = (flipY ?? y) / scale;
		let left = anchorX;
		let top = anchorY;
		/* x is the anchor's right edge, so a menu that would overflow flips left. */
		if (left + width > viewportW - margin) left = anchorX - width;
		flipped = top + height > viewportH - margin;
		if (flipped) top = anchorTop - height - 6;
		el.style.left = `${Math.max(margin, Math.min(left, viewportW - width - margin))}px`;
		el.style.top = `${Math.max(margin, Math.min(top, viewportH - height - margin))}px`;
		el.style.transformOrigin = `${flipped ? 'bottom' : 'top'} right`;
	}

	function close() {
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
			place();
		} else if (el.matches(':popover-open')) {
			el.hidePopover();
		}
	});

	$effect(() => {
		if (!open) return;
		const onPointerDown = (event: PointerEvent) => {
			if (popoverEl && !popoverEl.contains(event.target as Node)) close();
		};
		const onKeyDown = (event: KeyboardEvent) => handleKeydown(event);
		document.addEventListener('pointerdown', onPointerDown);
		document.addEventListener('keydown', onKeyDown);
		return () => {
			document.removeEventListener('pointerdown', onPointerDown);
			document.removeEventListener('keydown', onKeyDown);
		};
	});

	function choose(item: MenuItem) {
		if (item.disabled) return;
		open = false;
		onclose?.();
		returnFocusTo?.focus({ preventScroll: true });
		returnFocusTo = null;
		item.onSelect?.();
	}

	function move(direction: 1 | -1) {
		if (enabled.length === 0) return;
		const current = enabled.findIndex(({ index }) => index === activeIndex);
		const next = (current + direction + enabled.length) % enabled.length;
		activeIndex = enabled[next].index;
		if (popoverEl && document.activeElement !== popoverEl) popoverEl.focus({ preventScroll: true });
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
				activeIndex = enabled[0]?.index ?? -1;
				break;
			case 'End':
				event.preventDefault();
				activeIndex = enabled[enabled.length - 1]?.index ?? -1;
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
			default:
				break;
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
	class="custom-scroll scrollbar-hide m-0 max-h-[min(70dvh,30rem)] overflow-y-auto rounded-[12px] bg-[var(--menu-bg)] p-[5px] text-label shadow-menu backdrop-blur-3xl"
	style="position: fixed; inset: auto; min-width: {minWidth}rem;"
>
	{#each items as item, index (item.id)}
		{#if item.heading}
			<p class="px-2 pt-1.5 pb-1 text-[10.5px] font-semibold text-label-3">{item.heading}</p>
		{/if}
		{#if item.separatorBefore}
			<div class="mx-2 my-[5px] h-px bg-sep" role="separator"></div>
		{/if}
		<button
			type="button"
			role={item.checked === undefined ? 'menuitem' : 'menuitemradio'}
			tabindex="-1"
			disabled={item.disabled}
			aria-checked={item.checked}
			class="flex h-[26px] w-full items-center gap-2 rounded-[7px] px-2 text-left text-[13px] transition-colors duration-(--dur-1) outline-none
				{activeIndex === index && !item.disabled
				? item.danger
					? 'bg-bad text-white'
					: 'bg-accent text-accent-label'
				: item.danger
					? 'text-bad'
					: 'text-label'} disabled:opacity-35"
			onpointerenter={() => (activeIndex = index)}
			onpointermove={() => (activeIndex = index)}
			onclick={() => choose(item)}
		>
			<span class="grid size-[13px] shrink-0 place-items-center">
				{#if item.checked}
					<Check size={11} weight="bold" aria-hidden="true" />
				{/if}
			</span>
			{#if item.icon}
				<item.icon size={13} class="shrink-0 opacity-80" aria-hidden="true" />
			{/if}
			<span class="flex-1 truncate">{item.label}</span>
			{#if item.shortcut}
				<span
					class="text-[11px] tabular-nums {activeIndex === index && !item.disabled
						? 'opacity-70'
						: 'text-label-3'}"
				>
					{item.shortcut}
				</span>
			{/if}
		</button>
	{/each}
</div>
