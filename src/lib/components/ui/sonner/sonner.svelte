<script lang="ts">
	import { Toaster } from 'svelte-sonner';
	import { themeStore } from '#lib/stores/theme.svelte';
	import { CircleNotch, CheckCircle, XCircle, Info, Warning } from 'phosphor-svelte';

	const theme = $derived(themeStore.current);

	/*
	 * `unstyled: true` hands the whole surface over: sonner keeps its stacking,
	 * enter/exit and swipe motion, and we own the box. Its default skin is a
	 * fixed 356px bar that cannot answer a phone, and every one of its rules is
	 * more specific than ours, so either fight it or replace it.
	 *
	 * Sizing lives in layout.css (`--toast-w`, `--toast-pad`, `--toast-gap-bottom`)
	 * so the toast is a snackbar across a phone and a 24rem card on a desktop.
	 */
	const toastStyle = [
		'background: var(--toast-bg)',
		'color: var(--label)',
		'border: 0.5px solid var(--glass-line)',
		'border-radius: var(--toast-radius)',
		'box-shadow: var(--elevation-menu)',
		'backdrop-filter: var(--toast-blur)',
		'-webkit-backdrop-filter: var(--toast-blur)',
		'font-family: var(--font-sans)',
		'display: flex',
		'align-items: center',
		'width: var(--toast-w)',
		'min-width: 0',
		'max-width: none',
		'padding: var(--toast-pad)',
		'gap: 10px',
		'font-size: var(--toast-font)'
	].join('; ');
</script>

<Toaster
	{theme}
	position="bottom-center"
	offset={{ bottom: 'calc(var(--chrome-bottom) + var(--toast-gap-bottom))' }}
	mobileOffset={{ bottom: 'calc(var(--chrome-bottom) + var(--toast-gap-bottom))' }}
	gap={10}
	closeButton={false}
	richColors={false}
	toastOptions={{
		unstyled: true,
		classes: {
			toast: 'app-toast',
			title: 'app-toast-title',
			description: 'app-toast-desc',
			actionButton: 'app-toast-action',
			cancelButton: 'app-toast-cancel',
			icon: 'app-toast-icon'
		},
		style: toastStyle
	}}
>
	{#snippet loadingIcon()}
		<CircleNotch size={16} class="animate-spin" />
	{/snippet}
	{#snippet successIcon()}
		<CheckCircle size={16} weight="fill" class="text-good" />
	{/snippet}
	{#snippet errorIcon()}
		<XCircle size={16} weight="fill" class="text-bad" />
	{/snippet}
	{#snippet infoIcon()}
		<Info size={16} weight="fill" class="text-accent" />
	{/snippet}
	{#snippet warningIcon()}
		<Warning size={16} weight="fill" class="text-warn" />
	{/snippet}
</Toaster>
