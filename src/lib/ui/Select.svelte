<script lang="ts" generics="T extends string | number">
	import { CaretDown, Check } from 'phosphor-svelte';
	import { getUiScale } from '#lib/utils/ui-scale';
	import { placePopup } from './popover-placement';

	let {
		value = $bindable(),
		options,
		label,
		size = 'md',
		class: className = '',
		onchange
	}: {
		value: T;
		options: { value: T; label: string }[];
		label: string;
		size?: 'sm' | 'md';
		class?: string;
		onchange?: (value: T) => void;
	} = $props();

	let open = $state(false);
	let triggerEl = $state<HTMLButtonElement | null>(null);
	let listEl = $state<HTMLDivElement | null>(null);
	let activeIndex = $state(0);

	const uid = $props.id();
	const current = $derived(options.find((option) => option.value === value) ?? options[0]);

	const metrics = {
		sm: 'h-7 pl-3 pr-2 text-[11.5px]',
		md: 'h-8 pl-3.5 pr-2.5 text-[12.5px]'
	} as const;

	function openList() {
		if (open) return;
		open = true;
		activeIndex = Math.max(
			0,
			options.findIndex((option) => option.value === value)
		);
	}

	function close() {
		if (!open) return;
		open = false;
		triggerEl?.focus({ preventScroll: true });
	}

	function toggle() {
		if (open) close();
		else openList();
	}

	function choose(index: number) {
		const option = options[index];
		if (!option) return;
		open = false;
		triggerEl?.focus({ preventScroll: true });
		if (option.value === value) return;
		value = option.value;
		onchange?.(option.value);
	}

	function move(direction: 1 | -1) {
		if (options.length === 0) return;
		activeIndex = (activeIndex + direction + options.length) % options.length;
	}

	let typed = '';
	let typedAt = 0;

	/* First-letter typeahead, as native popup buttons have. */
	function typeahead(char: string) {
		const now = Date.now();
		typed = now - typedAt < 600 ? typed + char : char;
		typedAt = now;
		const match = options.findIndex((option) =>
			option.label.toLocaleLowerCase().startsWith(typed.toLocaleLowerCase())
		);
		if (match >= 0) activeIndex = match;
	}

	function onKeydown(event: KeyboardEvent) {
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
				activeIndex = 0;
				break;
			case 'End':
				event.preventDefault();
				activeIndex = options.length - 1;
				break;
			case 'Enter':
			case ' ':
				event.preventDefault();
				choose(activeIndex);
				break;
			case 'Escape':
				event.preventDefault();
				event.stopPropagation();
				close();
				break;
			case 'Tab':
				close();
				break;
			default:
				if (event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey) {
					event.preventDefault();
					typeahead(event.key);
				}
				break;
		}
	}

	function onTriggerKeydown(event: KeyboardEvent) {
		if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
		event.preventDefault();
		openList();
	}

	$effect(() => {
		const list = listEl;
		if (!list) return;
		if (open) {
			const rect = triggerEl?.getBoundingClientRect();
			/* Rects are visual px under zoom; placement uses layout px. */
			const scale = getUiScale();
			const triggerWidth = (rect?.width ?? 0) / scale;
			list.style.minWidth = `${triggerWidth}px`;
			if (!list.matches(':popover-open')) list.showPopover();
			if (rect) {
				// Popups wider than their button centre on it; narrower ones align left.
				const offset = list.offsetWidth > triggerWidth ? (triggerWidth - list.offsetWidth) / 2 : 0;
				placePopup(list, {
					x: rect.left / scale + offset,
					y: rect.bottom / scale + 6,
					flipY: rect.top / scale - 6
				});
			}
			list.focus({ preventScroll: true });
		} else if (list.matches(':popover-open')) {
			list.hidePopover();
		}
	});

	$effect(() => {
		if (!open) return;
		const onPointerDown = (event: PointerEvent) => {
			const target = event.target as Node;
			if (listEl?.contains(target) || triggerEl?.contains(target)) return;
			open = false;
		};
		document.addEventListener('pointerdown', onPointerDown);
		return () => document.removeEventListener('pointerdown', onPointerDown);
	});
</script>

<button
	bind:this={triggerEl}
	type="button"
	aria-haspopup="listbox"
	aria-expanded={open}
	aria-label={label}
	onclick={toggle}
	onkeydown={onTriggerKeydown}
	class="field tap inline-flex min-w-0 items-center justify-between gap-1.5 rounded-full border-0 text-left text-label outline-none pointer-coarse:!min-h-0 {metrics[
		size
	]} {className}"
>
	<span class="truncate">{current?.label ?? ''}</span>
	<CaretDown
		size={size === 'sm' ? 9 : 10}
		weight="bold"
		class="shrink-0 text-label-3 transition-[rotate] duration-(--dur-2) ease-(--ease-standard) {open
			? 'rotate-180'
			: ''}"
		aria-hidden="true"
	/>
</button>

<div
	bind:this={listEl}
	popover="manual"
	role="listbox"
	data-select-list
	data-state={open ? 'open' : 'closed'}
	tabindex="-1"
	aria-label={label}
	aria-activedescendant="{uid}-option-{activeIndex}"
	onkeydown={onKeydown}
	class="custom-scroll scrollbar-hide m-0 max-h-[min(60dvh,22rem)] overflow-y-auto rounded-[12px] bg-[var(--glass-strong)] p-[5px] text-label shadow-menu backdrop-blur-3xl"
	style="position: fixed; inset: auto;"
>
	{#each options as option, index (option.value)}
		<div
			role="option"
			id="{uid}-option-{index}"
			tabindex="-1"
			aria-selected={option.value === value}
			onpointerenter={() => (activeIndex = index)}
			onclick={() => choose(index)}
			onkeydown={(event) => {
				if (event.key !== 'Enter' && event.key !== ' ') return;
				event.preventDefault();
				choose(index);
			}}
			class="flex h-7 cursor-default items-center gap-2 rounded-[7px] px-2 text-[13px] transition-colors duration-(--dur-1) pointer-coarse:h-11
				{activeIndex === index ? 'bg-accent text-accent-label' : 'text-label'}"
		>
			<span class="grid size-[13px] shrink-0 place-items-center">
				{#if option.value === value}
					<Check size={11} weight="bold" aria-hidden="true" />
				{/if}
			</span>
			<span class="truncate">{option.label}</span>
		</div>
	{/each}
</div>
