<script lang="ts">
	import { Toaster } from 'svelte-sonner';
	import { themeStore } from '#lib/stores/theme.svelte';
	import { installToastLayer } from '#lib/utils/toast-layer';
	import { CircleNotch, CheckCircle, XCircle, Info, Warning } from 'phosphor-svelte';

	const theme = $derived(themeStore.current);

	/*
	 * Sonner renders its own section; the wrapper is just a stable handle for
	 * lifting that section into the top layer (see `toast-layer.ts`), so a toast
	 * is never dimmed by an open dialog's scrim.
	 */
	let layerEl = $state<HTMLDivElement | null>(null);

	$effect(() => {
		const wrapper = layerEl;
		if (!wrapper) return;
		return installToastLayer(wrapper);
	});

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
		'border: 0',
		'border-radius: var(--toast-radius)',
		'box-shadow: inset 0 1px 0 var(--glass-highlight), 0 0 0 1px var(--glass-line), 0 14px 36px -10px var(--glass-shadow), 0 2px 8px -2px rgba(0, 0, 0, 0.14)',
		'backdrop-filter: var(--toast-blur)',
		'-webkit-backdrop-filter: var(--toast-blur)',
		'font-family: var(--font-sans)',
		'display: flex',
		'align-items: center',
		'width: var(--toast-w)',
		'min-width: 0',
		'max-width: none',
		'padding: var(--toast-pad)',
		'gap: 11px',
		'font-size: var(--toast-font)'
	].join('; ');
</script>

<div bind:this={layerEl} class="contents">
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
			<span class="app-toast-badge app-toast-badge-loading" aria-hidden="true">
				<CircleNotch size={14} weight="bold" data-spinner class="animate-spin text-label-2" />
			</span>
		{/snippet}
		{#snippet successIcon()}
			<span class="app-toast-badge app-toast-badge-success" aria-hidden="true">
				<CheckCircle size={15} weight="fill" class="text-good" />
			</span>
		{/snippet}
		{#snippet errorIcon()}
			<span class="app-toast-badge app-toast-badge-error" aria-hidden="true">
				<XCircle size={15} weight="fill" class="text-bad" />
			</span>
		{/snippet}
		{#snippet infoIcon()}
			<span class="app-toast-badge app-toast-badge-info" aria-hidden="true">
				<Info size={15} weight="fill" class="text-accent" />
			</span>
		{/snippet}
		{#snippet warningIcon()}
			<span class="app-toast-badge app-toast-badge-warning" aria-hidden="true">
				<Warning size={15} weight="fill" class="text-warn" />
			</span>
		{/snippet}
	</Toaster>
</div>

<style>
	:global([data-toast-layer]) {
		position: fixed;
		inset: auto;
		width: auto;
		height: auto;
		margin: 0;
		padding: 0;
		border: 0;
		overflow: visible;
		background: transparent;
		color: inherit;
	}

	:global([data-sonner-toaster]) {
		--width: var(--toast-w) !important;
	}

	@media (max-width: 47.99rem) {
		:global([data-sonner-toaster]) {
			left: 50% !important;
			right: auto !important;
			width: var(--toast-w) !important;
			transform: translateX(-50%) !important;
		}

		:global([data-sonner-toast]) {
			width: var(--toast-w) !important;
		}
	}

	:global(.app-toast) {
		min-height: 3rem;
		line-height: 1.35;
		position: relative;
		overflow: hidden;
	}

	:global(.app-toast[data-type='success']) {
		background: linear-gradient(
			135deg,
			color-mix(in srgb, var(--good) 11%, var(--toast-bg)),
			var(--toast-bg) 52%
		) !important;
	}

	:global(.app-toast[data-type='error']) {
		background: linear-gradient(
			135deg,
			color-mix(in srgb, var(--bad) 12%, var(--toast-bg)),
			var(--toast-bg) 52%
		) !important;
	}

	:global(.app-toast[data-type='warning']) {
		background: linear-gradient(
			135deg,
			color-mix(in srgb, var(--warn) 12%, var(--toast-bg)),
			var(--toast-bg) 52%
		) !important;
	}

	:global(.app-toast[data-type='info']) {
		background: linear-gradient(
			135deg,
			color-mix(in srgb, var(--accent) 11%, var(--toast-bg)),
			var(--toast-bg) 52%
		) !important;
	}

	:global([data-perf='low'] .app-toast) {
		background: var(--bg-elev) !important;
		backdrop-filter: none !important;
		-webkit-backdrop-filter: none !important;
	}

	:global(.app-toast [data-content]),
	:global(.app-toast-content) {
		display: flex;
		flex: 1;
		min-width: 0;
		flex-direction: column;
		gap: 2px;
	}

	:global(.app-toast-title) {
		font-size: var(--toast-font);
		font-weight: 560;
		letter-spacing: -0.008em;
		line-height: 1.34;
		color: var(--label);
	}

	:global(.app-toast-desc) {
		font-size: 0.78125rem;
		font-weight: 400;
		line-height: 1.4;
		color: var(--label-2);
	}

	:global(.app-toast-icon) {
		display: grid;
		place-items: center;
		flex: none;
		width: 28px;
		height: 28px;
	}

	:global(.app-toast-badge) {
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		border-radius: 9999px;
		border: 1px solid var(--sep);
	}

	:global(.app-toast-badge-loading) {
		background: var(--fill);
	}

	:global(.app-toast-badge-success) {
		background: color-mix(in srgb, var(--good) 16%, transparent);
		border-color: color-mix(in srgb, var(--good) 26%, transparent);
	}

	:global(.app-toast-badge-error) {
		background: color-mix(in srgb, var(--bad) 16%, transparent);
		border-color: color-mix(in srgb, var(--bad) 26%, transparent);
	}

	:global(.app-toast-badge-info) {
		background: color-mix(in srgb, var(--accent) 16%, transparent);
		border-color: color-mix(in srgb, var(--accent) 26%, transparent);
	}

	:global(.app-toast-badge-warning) {
		background: color-mix(in srgb, var(--warn) 16%, transparent);
		border-color: color-mix(in srgb, var(--warn) 26%, transparent);
	}

	:global(.app-toast-action),
	:global(.app-toast-cancel) {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		flex: none;
		min-height: 1.875rem;
		padding: 0 0.75rem;
		border-radius: 9999px;
		font-size: 0.75rem;
		font-weight: 600;
		transition:
			background-color var(--dur-1) var(--ease-out),
			transform var(--dur-1) var(--ease-out);
	}

	:global(.app-toast-action) {
		margin-left: auto;
		background: var(--accent-soft);
		color: var(--accent-text);
		border: 1px solid color-mix(in srgb, var(--accent) 24%, transparent);
	}

	:global(.app-toast-cancel) {
		background: var(--fill);
		color: var(--label-2);
	}

	@media (hover: hover) {
		:global(.app-toast-action:hover) {
			background: color-mix(in srgb, var(--accent) 24%, transparent);
		}
		:global(.app-toast-cancel:hover) {
			background: var(--fill-2);
			color: var(--label);
		}
	}

	:global(.app-toast-action:active),
	:global(.app-toast-cancel:active) {
		transform: scale(0.96);
	}

	@media (pointer: coarse) {
		:global(.app-toast-action),
		:global(.app-toast-cancel) {
			min-height: 2.375rem;
			padding: 0 0.875rem;
		}
	}
</style>
