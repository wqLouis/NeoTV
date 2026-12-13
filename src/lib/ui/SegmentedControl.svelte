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
		label
	}: {
		options: Option[];
		value: T;
		onchange?: (value: T) => void;
		class?: string;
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

	/*
	 * One height for every tab group in the app. A `size` prop let two of these
	 * sit in the same settings group at 34 and 38px, which reads as a mistake
	 * rather than a hierarchy — a segmented control is one control.
	 *
	 * The pill keeps its size; the touch target grows around it. A 44 px pill is
	 * thick enough to read as a different control, and three of them in a row
	 * looked like a slab on a phone — the halo gives the thumb the target
	 * without redrawing the control.
	 */
	const height = 'h-7 text-[11px]';
	const halo =
		"pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:-inset-y-2 pointer-coarse:after:rounded-full pointer-coarse:after:content-['']";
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
			class="relative z-10 inline-flex min-w-0 flex-1 items-center justify-center gap-1 rounded-full px-3 font-medium whitespace-nowrap transition-colors duration-(--dur-2) {height} {halo} {option.value ===
			value
				? 'text-label'
				: 'text-label-2 hover:text-label'}"
		>
			{#if option.icon}
				<option.icon size={12} aria-hidden="true" />
			{/if}
			{option.label}
		</button>
	{/each}
</div>
