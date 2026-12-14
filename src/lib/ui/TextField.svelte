<script lang="ts">
	let {
		value = $bindable(''),
		label,
		placeholder = '',
		description,
		error,
		type = 'text',
		inputmode,
		autocomplete = 'off',
		monospace = false,
		disabled = false,
		class: className = '',
		onsubmit
	}: {
		value?: string;
		label: string;
		placeholder?: string;
		description?: string;
		error?: string;
		type?: 'text' | 'url' | 'number' | 'password';
		inputmode?: 'text' | 'url' | 'numeric';
		autocomplete?: AutoFill;
		monospace?: boolean;
		disabled?: boolean;
		class?: string;
		onsubmit?: (value: string) => void;
	} = $props();

	const uid = $props.id();
	const describedBy = $derived(
		[description && `${uid}-help`, error && `${uid}-error`].filter(Boolean).join(' ')
	);

	function handleKeydown(event: KeyboardEvent) {
		if (event.key !== 'Enter') return;
		event.preventDefault();
		onsubmit?.(value.trim());
	}
</script>

<div class="flex min-w-0 flex-col gap-1 {className}">
	<label for={uid} class="text-footnote font-medium text-label-2">{label}</label>
	<input
		id={uid}
		bind:value
		{type}
		{placeholder}
		{inputmode}
		{autocomplete}
		{disabled}
		aria-invalid={error ? 'true' : undefined}
		aria-describedby={describedBy || undefined}
		onkeydown={handleKeydown}
		class="field h-8 w-full rounded-control border border-transparent px-2.5 text-base text-label focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-40 sm:text-body {monospace
			? 'font-mono sm:text-subhead'
			: ''}"
	/>
	{#if error}
		<p id="{uid}-error" class="text-footnote text-bad-text" role="alert">{error}</p>
	{:else if description}
		<p id="{uid}-help" class="text-footnote text-label-3">{description}</p>
	{/if}
</div>
