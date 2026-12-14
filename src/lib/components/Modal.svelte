<script lang="ts">
	import { modalStore } from '#lib/stores/modal.svelte';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';

	let dialogEl = $state<HTMLDialogElement | null>(null);

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;

		const cleanup = enableLightDismissFallback(dialog);

		if (modalStore.showModal) showDialog(dialog);
		else hideDialog(dialog);

		return cleanup;
	});

	function handleClose() {
		const action = dialogEl?.returnValue ?? '';
		if (dialogEl) dialogEl.returnValue = '';

		if (action === 'confirm') modalStore.info?.onConfirm?.();
		else if (action === 'cancel') modalStore.info?.onCancel?.();

		modalStore.hide();
	}
</script>

<dialog
	bind:this={dialogEl}
	data-sheet
	closedby="any"
	aria-labelledby="app-modal-title"
	onclose={handleClose}
	class="m-auto w-[min(21rem,calc(100%-2rem))]"
>
	{#if modalStore.info}
		<form
			method="dialog"
			class="glass-strong overflow-hidden rounded-[20px] p-5 text-center text-label"
		>
			<h2 id="app-modal-title" class="text-headline text-label">{modalStore.info.title}</h2>
			<p class="mt-1.5 text-subhead leading-relaxed whitespace-pre-line text-label-2">
				{modalStore.info.content}
			</p>
			<div class="mt-5 flex justify-center gap-2">
				{#if modalStore.info.cancelText}
					<button
						value="cancel"
						class="press h-9 flex-1 rounded-full bg-fill text-subhead font-medium text-label transition-colors hover:bg-fill-2 pointer-coarse:h-11"
					>
						{modalStore.info.cancelText}
					</button>
				{/if}
				<button
					value="confirm"
					class="press h-9 flex-1 rounded-full bg-accent text-subhead font-medium text-accent-label transition-[filter] hover:brightness-105 pointer-coarse:h-11"
				>
					{modalStore.info.confirmText ?? '确定'}
				</button>
			</div>
		</form>
	{/if}
</dialog>
