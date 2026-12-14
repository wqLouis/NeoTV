<script lang="ts">
	import type { Snippet } from 'svelte';

	type Variant = 'primary' | 'secondary' | 'glass' | 'ghost' | 'danger';
	type Size = 'sm' | 'md' | 'lg' | 'icon';

	let {
		variant = 'secondary',
		size = 'md',
		children,
		onclick,
		disabled = false,
		type = 'button',
		class: className = '',
		label
	}: {
		variant?: Variant;
		size?: Size;
		children: Snippet;
		onclick?: (event: MouseEvent) => void;
		disabled?: boolean;
		type?: 'button' | 'submit';
		class?: string;
		label?: string;
	} = $props();

	const base =
		'press inline-flex shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap font-medium disabled:pointer-events-none disabled:opacity-35';

	const variants: Record<Variant, string> = {
		primary:
			'bg-accent text-accent-label shadow-[inset_0_1px_0_rgba(255,255,255,0.38),0_1px_3px_rgba(0,0,0,0.18)] hover:brightness-105',
		secondary: 'glass text-label hover:brightness-110',
		glass: 'glass text-label hover:brightness-110',
		ghost: 'text-label-2 hover:bg-fill hover:text-label',
		danger: 'bg-bad text-white hover:opacity-90'
	};

	const sizes: Record<Size, string> = {
		sm: 'h-7 rounded-control px-3 text-footnote pointer-coarse:min-h-11',
		md: 'h-8 rounded-control px-3.5 text-subhead pointer-coarse:min-h-11',
		lg: 'h-10 rounded-tile px-5 text-body pointer-coarse:min-h-11',
		icon: 'size-8 rounded-control pointer-coarse:size-11'
	};
</script>

<button
	{type}
	{disabled}
	class="{base} {variants[variant]} {sizes[size]} {className}"
	aria-label={label}
	{onclick}
>
	{@render children()}
</button>
