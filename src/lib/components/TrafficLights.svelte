<script lang="ts">
	import { invoke, isTauri } from '@tauri-apps/api/core';
	import { getCurrentWindow } from '@tauri-apps/api/window';

	let isMaximized = $state(false);
	let hovered = $state<'close' | 'minimize' | 'zoom' | null>(null);

	async function checkMaximized() {
		if (!isTauri()) return;
		try {
			isMaximized = await invoke<boolean>('window_is_maximized');
		} catch {
			isMaximized = false;
		}
	}

	async function handleMinimize() {
		if (!isTauri()) return;
		try {
			await invoke('window_minimize');
		} catch (error) {
			console.error('[Window] Failed to minimize:', error);
		}
	}

	async function handleMaximize() {
		if (!isTauri()) return;
		try {
			await invoke('window_maximize');
		} catch (error) {
			console.error('[Window] Failed to toggle maximize:', error);
		}
		isMaximized = !isMaximized;
	}

	async function handleClose() {
		if (!isTauri()) return;
		try {
			await invoke('window_close');
		} catch (error) {
			console.error('[Window] Failed to close:', error);
		}
	}

	if (isTauri())
		getCurrentWindow().onResized(() => {
			checkMaximized();
		});

	$effect(() => {
		if (isTauri()) checkMaximized();
	});
</script>

<div class="flex items-center gap-2" role="group" aria-label="窗口控制">
	<button
		type="button"
		aria-label="关闭窗口"
		onclick={handleClose}
		onpointerenter={() => (hovered = 'close')}
		onpointerleave={() => (hovered = null)}
		class="group grid size-[12px] place-items-center rounded-full bg-[#ff5f57] transition-[filter] hover:brightness-110"
	>
		{#if hovered === 'close'}
			<svg viewBox="0 0 12 12" class="size-[7px] text-[#4c0000]" aria-hidden="true">
				<path
					d="M3.2 3.2l5.6 5.6M8.8 3.2l-5.6 5.6"
					stroke="currentColor"
					stroke-width="1.5"
					stroke-linecap="round"
				/>
			</svg>
		{/if}
	</button>
	<button
		type="button"
		aria-label="最小化窗口"
		onclick={handleMinimize}
		onpointerenter={() => (hovered = 'minimize')}
		onpointerleave={() => (hovered = null)}
		class="grid size-[12px] place-items-center rounded-full bg-[#febc2e] transition-[filter] hover:brightness-110"
	>
		{#if hovered === 'minimize'}
			<svg viewBox="0 0 12 12" class="size-[7px] text-[#5a3a00]" aria-hidden="true">
				<path d="M2.6 6h6.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
			</svg>
		{/if}
	</button>
	<button
		type="button"
		aria-label={isMaximized ? '还原窗口' : '最大化窗口'}
		onclick={handleMaximize}
		onpointerenter={() => (hovered = 'zoom')}
		onpointerleave={() => (hovered = null)}
		class="grid size-[12px] place-items-center rounded-full bg-[#28c840] transition-[filter] hover:brightness-110"
	>
		{#if hovered === 'zoom'}
			<svg viewBox="0 0 12 12" class="size-[7px] text-[#0a4300]" aria-hidden="true">
				<path
					d="M3 9V6.2M3 9h2.8M9 3V5.8M9 3H6.2"
					stroke="currentColor"
					stroke-width="1.4"
					stroke-linecap="round"
				/>
			</svg>
		{/if}
	</button>
</div>
