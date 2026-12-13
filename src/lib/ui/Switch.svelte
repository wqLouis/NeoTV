<script lang="ts">
	let {
		checked = $bindable(false),
		label,
		onchange,
		disabled = false
	}: {
		checked?: boolean;
		label: string;
		onchange?: (checked: boolean) => void;
		disabled?: boolean;
	} = $props();
</script>

<button
	type="button"
	role="switch"
	aria-checked={checked}
	aria-label={label}
	{disabled}
	onclick={() => {
		checked = !checked;
		onchange?.(checked);
	}}
	class="relative h-[24px] w-[42px] shrink-0 rounded-full transition-colors duration-200 after:absolute after:inset-0 after:content-[''] disabled:opacity-35 pointer-coarse:after:-inset-2.5
		{checked
		? 'bg-accent shadow-[inset_0_1px_0_rgba(255,255,255,0.3)]'
		: 'bg-fill-3 shadow-[inset_0_1px_2px_rgba(0,0,0,0.15)]'}"
>
	<span
		aria-hidden="true"
		class="absolute top-[2px] left-[2px] size-[20px] rounded-full bg-white shadow-[0_1px_4px_rgba(0,0,0,0.35)] transition-transform duration-200"
		style="transform: translateX({checked
			? 18
			: 0}px); transition-timing-function: var(--ease-standard);"
	></span>
</button>
