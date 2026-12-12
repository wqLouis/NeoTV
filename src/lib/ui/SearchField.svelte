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

	const metrics = {
		sm: { height: 'h-7', text: 'text-[12.5px]', icon: 12, pad: 'pl-[26px]', right: 'pr-6' },
		md: { height: 'h-9', text: 'text-[13px]', icon: 14, pad: 'pl-8', right: 'pr-7' }
	} as const;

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
			? metrics[size].right
			: 'pr-2.5'} w-full rounded-full border-0 text-label outline-none [&::-webkit-search-cancel-button]:hidden"
	/>
	{#if value}
		<button
			type="button"
			aria-label="清除搜索"
			tabindex="-1"
			onclick={clear}
			class="press absolute right-[3px] grid size-[18px] place-items-center rounded-full bg-fill-3 text-label-2 hover:bg-fill-3 hover:text-label"
		>
			<X size={8} weight="bold" aria-hidden="true" />
		</button>
	{/if}
</form>
