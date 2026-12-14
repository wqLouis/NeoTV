<script lang="ts">
	import { MagnifyingGlass, X } from 'phosphor-svelte';

	let {
		value = $bindable(''),
		placeholder = '搜索',
		onsubmit,
		oninput,
		size = 'sm',
		class: className = '',
		label
	}: {
		value?: string;
		placeholder?: string;
		onsubmit?: (value: string) => void;
		oninput?: (value: string) => void;
		size?: 'sm' | 'md';
		class?: string;
		label?: string;
	} = $props();

	let inputEl = $state<HTMLInputElement | null>(null);

	// `inset` keeps the 18px clear button the same distance from the field's top,
	// bottom and right edges — 5px on the 28px pill, 9px on the 36px one — so it
	// sits concentrically instead of jammed into the corner. `right` is the
	// input's padding when the button is mounted: inset + 18px button + a 4px
	// gap, so the text stops before the button instead of running under it.
	const metrics = {
		sm: {
			height: 'h-7',
			text: 'text-base sm:text-subhead',
			icon: 12,
			pad: 'pl-[26px]',
			right: 'pr-[27px]',
			inset: 'right-[5px]'
		},
		md: {
			height: 'h-9',
			text: 'text-base sm:text-body',
			icon: 14,
			pad: 'pl-8',
			right: 'pr-[31px]',
			inset: 'right-[9px]'
		}
	} as const;

	// Touch pointers: `.field` in layout.css lifts the pill to 44px, so the
	// button keeps 13px on every side there (44 - 18 = 26, half each side) and
	// the text padding follows it.
	const coarseInset = 'pointer-coarse:right-[13px]';
	const coarseTextPad = 'pointer-coarse:pr-[35px]';

	// 18px of artwork, centred; `::after` grows the tap target to 24px on
	// touch pointers without growing the circle or the pill.
	const clearClass = $derived(
		`press absolute top-1/2 ${metrics[size].inset} ${coarseInset} grid size-[18px] -translate-y-1/2 place-items-center rounded-full bg-fill-3 text-label-2 after:absolute after:inset-0 after:rounded-full after:content-[''] hover:bg-fill-3 hover:text-label pointer-coarse:after:-inset-[13px]`
	);

	export function focus() {
		inputEl?.focus();
		inputEl?.select();
	}

	function submit(event: SubmitEvent) {
		event.preventDefault();
		onsubmit?.(value.trim());
	}

	function handleKeydown(event: KeyboardEvent) {
		if (event.key !== 'Escape') return;
		event.stopPropagation();
		if (value) {
			event.preventDefault();
			value = '';
			oninput?.('');
			onsubmit?.('');
		} else {
			inputEl?.blur();
		}
	}

	function clear() {
		value = '';
		oninput?.('');
		onsubmit?.('');
		inputEl?.focus();
	}
</script>

<!--
	A search field inside the toolbar sits in a drag region: opt the whole
	form out so pressing its padding focuses the input instead of moving the
	window.
-->
<form
	onsubmit={submit}
	class="group relative flex items-center {className}"
	role="search"
	data-tauri-drag-region="false"
>
	<MagnifyingGlass
		size={metrics[size].icon}
		class="pointer-events-none absolute {size === 'sm'
			? 'left-[7px]'
			: 'left-2.5'} text-label-3 transition-colors duration-(--dur-2) group-focus-within:text-label-2"
		aria-hidden="true"
	/>
	<input
		bind:this={inputEl}
		bind:value
		type="search"
		{placeholder}
		aria-label={label ?? placeholder}
		enterkeyhint="search"
		autocomplete="off"
		autocapitalize="off"
		spellcheck={false}
		data-1p-ignore
		oninput={(event) => oninput?.(event.currentTarget.value)}
		onkeydown={handleKeydown}
		class="field {metrics[size].height} {metrics[size].text} {metrics[size].pad} {value
			? `${metrics[size].right} ${coarseTextPad}`
			: 'pr-2.5'} w-full rounded-full border border-transparent text-label focus-visible:outline-2 focus-visible:outline-accent [&::-webkit-search-cancel-button]:hidden"
	/>
	{#if value}
		<button type="button" aria-label="清除搜索" onclick={clear} class={clearClass}>
			<X size={8} weight="bold" aria-hidden="true" />
		</button>
	{/if}
</form>
