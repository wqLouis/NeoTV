<script lang="ts">
	import { Toaster } from 'svelte-sonner';
	import { themeStore } from '#lib/stores/theme.svelte';
	import { CircleNotch, CheckCircle, XCircle, Info, Warning } from 'phosphor-svelte';

	const theme = $derived(themeStore.current);
</script>

<Toaster
	{theme}
	position="bottom-center"
	offset={78}
	gap={10}
	closeButton={false}
	richColors={false}
	toastOptions={{
		classes: {
			toast: 'app-toast',
			title: 'app-toast-title',
			description: 'app-toast-desc',
			actionButton: 'app-toast-action',
			cancelButton: 'app-toast-cancel',
			icon: 'app-toast-icon'
		},
		style:
			'background: var(--toast-bg); color: var(--label); border: 0.5px solid var(--glass-line); border-radius: 12px; box-shadow: var(--elevation-menu); backdrop-filter: var(--toast-blur); -webkit-backdrop-filter: var(--toast-blur); font-family: var(--font-sans); font-size: 13px; min-width: 13rem; width: fit-content; max-width: 24rem; left: 0; right: 0; margin-inline: auto; padding: 9px 12px;'
	}}
>
	{#snippet loadingIcon()}
		<CircleNotch size={14} class="animate-spin" />
	{/snippet}
	{#snippet successIcon()}
		<CheckCircle size={14} weight="fill" class="text-good" />
	{/snippet}
	{#snippet errorIcon()}
		<XCircle size={14} weight="fill" class="text-bad" />
	{/snippet}
	{#snippet infoIcon()}
		<Info size={14} weight="fill" class="text-accent" />
	{/snippet}
	{#snippet warningIcon()}
		<Warning size={14} weight="fill" class="text-warn" />
	{/snippet}
</Toaster>
