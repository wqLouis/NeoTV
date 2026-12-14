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

	let containerEl = $state<HTMLDivElement | null>(null);

	function select(next: T) {
		if (next === value) return;
		value = next;
		onchange?.(next);
	}

	function handleKeydown(event: KeyboardEvent) {
		if (options.length === 0) return;
		let nextIndex: number;
		if (event.key === 'ArrowRight') nextIndex = (index + 1) % options.length;
		else if (event.key === 'ArrowLeft') nextIndex = (index - 1 + options.length) % options.length;
		else if (event.key === 'Home') nextIndex = 0;
		else if (event.key === 'End') nextIndex = options.length - 1;
		else return;
		event.preventDefault();
		select(options[nextIndex].value);
		containerEl?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[nextIndex]?.focus();
	}

	const height = 'h-7 text-footnote';
	const halo =
		"pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:-inset-y-2 pointer-coarse:after:rounded-full pointer-coarse:after:content-['']";
</script>

<div
	bind:this={containerEl}
	role="tablist"
	aria-label={label}
	class="relative inline-flex items-stretch rounded-full bg-fill p-[3px] shadow-[inset_0_1px_2px_rgba(0,0,0,0.12)] {className}"
>
	<span
		aria-hidden="true"
		class="pointer-events-none absolute inset-y-[3px] left-[3px] rounded-full bg-[var(--seg-thumb)] shadow-[0_1px_3px_rgba(0,0,0,0.3),inset_0_1px_0_rgba(255,255,255,0.2)] transition-transform duration-(--dur-3) ease-(--ease-standard)"
		style="width: calc((100% - 0.375rem) / {options.length}); transform: translateX({index *
			100}%);"
	></span>
	{#each options as option (option.value)}
		<button
			type="button"
			role="tab"
			tabindex={option.value === value ? 0 : -1}
			aria-selected={option.value === value}
			onclick={() => select(option.value)}
			onkeydown={handleKeydown}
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
