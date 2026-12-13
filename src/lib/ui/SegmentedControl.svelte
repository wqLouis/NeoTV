<script lang="ts" generics="T extends string">
	import type { MenuIcon } from './menu-types';

	interface Option {
		value: T;
		label: string;
		icon?: MenuIcon;
	}

	let {
		options,
		value = $bindable(),
		onchange,
		class: className = '',
		size = 'md',
		label
	}: {
		options: Option[];
		value: T;
		onchange?: (value: T) => void;
		class?: string;
		size?: 'sm' | 'md';
		label?: string;
	} = $props();

	let index = $derived(
		Math.max(
			0,
			options.findIndex((option) => option.value === value)
		)
	);

	function select(next: T) {
		if (next === value) return;
		value = next;
		onchange?.(next);
	}

	/* Coarse pointers get a full touch target; the pill grows with it so the
	   thumb shadow still matches the option. */
	const heights = {
		sm: 'h-7 text-[11px] pointer-coarse:h-11',
		md: 'h-8 text-[12px] pointer-coarse:h-11'
	};
</script>

<div
	role="tablist"
	aria-label={label}
	class="relative inline-flex items-stretch rounded-full bg-fill p-[3px] shadow-[inset_0_1px_2px_rgba(0,0,0,0.12)] {className}"
>
	<span
		aria-hidden="true"
		class="pointer-events-none absolute inset-y-[3px] left-[3px] rounded-full bg-[var(--seg-thumb)] shadow-[0_1px_3px_rgba(0,0,0,0.3),inset_0_1px_0_rgba(255,255,255,0.2)] transition-[transform,width] duration-(--dur-4) ease-(--ease-spring)"
		style="width: calc((100% - 0.375rem) / {options.length}); transform: translateX({index *
			100}%); "
	></span>
	{#each options as option (option.value)}
		<button
			type="button"
			role="tab"
			aria-selected={option.value === value}
			onclick={() => select(option.value)}
			class="relative z-10 inline-flex min-w-0 flex-1 items-center justify-center gap-1 rounded-full px-3 font-medium whitespace-nowrap transition-colors duration-(--dur-2) {heights[
				size
			]} {option.value === value ? 'text-label' : 'text-label-2 hover:text-label'}"
		>
			{#if option.icon}
				<option.icon size={12} aria-hidden="true" />
			{/if}
			{option.label}
		</button>
	{/each}
</div>
