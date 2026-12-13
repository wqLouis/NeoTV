<script lang="ts">
	/**
	 * Pick the episodes to keep.
	 *
	 * One 下载 tap used to mean one episode; a series is watched in runs, so the
	 * same tap now asks which ones. A native modal sheet like the source panel:
	 * a scrim, a capped list, and a footer that says exactly what the button will
	 * do (下载 N 集). Episodes already queued or on disk are marked and cannot be
	 * picked twice — asking twice is not two downloads.
	 *
	 * The parent owns the work: `onconfirm` receives the chosen indices in list
	 * order and may be async (a 番剧 has to resolve each episode through its rule
	 * first), during which the sheet stays open and says what it is doing.
	 */
	import { Check, DownloadSimple, CircleNotch, X } from 'phosphor-svelte';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';

	export interface PickableEpisode {
		/** What the viewer reads: 第03集, 正片, SP1. */
		label: string;
		/** Already queued, running or on disk. */
		existing?: boolean;
	}

	let {
		open = $bindable(false),
		title,
		episodes,
		summary = '',
		confirmLabel,
		busyText = '正在加入下载…',
		onconfirm
	}: {
		open?: boolean;
		title: string;
		episodes: PickableEpisode[];
		summary?: string;
		/** Overrides the footer button text; defaults to 下载 N 集. */
		confirmLabel?: string;
		busyText?: string;
		onconfirm: (indices: number[]) => void | Promise<void>;
	} = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let busy = $state(false);
	/** Indices are the source's own order; the set is what the footer counts. */
	let chosen = $state<Set<number>>(new Set());

	const available = $derived(
		episodes
			.map((episode, index) => ({ episode, index }))
			.filter(({ episode }) => !episode.existing)
	);
	const count = $derived(chosen.size);
	const allChosen = $derived(available.length > 0 && count === available.length);

	/* A fresh open starts from nothing chosen: the sheet asks, it does not guess. */
	function reset() {
		chosen = new Set();
		busy = false;
	}

	$effect(() => {
		const el = dialogEl;
		if (!el) return;
		if (open) {
			if (!el.open) {
				reset();
				showDialog(el);
			}
		} else if (el.open) {
			hideDialog(el);
		}
	});

	/* Esc, the backdrop and the close button all leave through the same door. */
	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		return enableLightDismissFallback(dialog);
	});

	function toggle(index: number) {
		const next = new Set(chosen);
		if (next.has(index)) next.delete(index);
		else next.add(index);
		chosen = next;
	}

	function toggleAll() {
		chosen = allChosen ? new Set() : new Set(available.map(({ index }) => index));
	}

	function requestClose() {
		open = false;
	}

	async function confirm() {
		if (busy || count === 0) return;
		busy = true;
		try {
			await onconfirm([...chosen].sort((a, b) => a - b));
			open = false;
		} finally {
			busy = false;
		}
	}

	const buttonLabel = $derived(confirmLabel ?? (count === 0 ? '下载' : `下载 ${count} 集`));
</script>

<dialog
	bind:this={dialogEl}
	data-sheet
	closedby="any"
	aria-labelledby="episode-download-title"
	onclose={() => (open = false)}
	class="m-auto max-h-[min(40rem,calc(var(--app-h)-1.5rem))] w-[calc(100%-1.5rem)] max-w-[min(30rem,calc(var(--app-w)-3rem))] max-md:m-0 max-md:max-h-none max-md:w-[var(--app-w)] max-md:max-w-none"
>
	<div
		class="flex max-h-[min(40rem,calc(var(--app-h)-1.5rem))] flex-col overflow-hidden rounded-[18px] border border-sep/80 bg-elev text-label shadow-float focus-visible:outline-none max-md:h-[var(--app-h)] max-md:max-h-none max-md:rounded-none max-md:border-0"
		data-panel
		tabindex="-1"
	>
		<header
			class="flex items-center gap-3 border-b border-sep/60 px-4 py-3 max-md:pt-[max(0.75rem,var(--safe-top))]"
		>
			<div class="min-w-0 flex-1">
				<h2 id="episode-download-title" class="truncate text-headline text-label">下载选集</h2>
				<p class="mt-0.5 truncate text-caption text-label-3">
					{[title, summary].filter(Boolean).join(' · ')}
				</p>
			</div>
			<button
				type="button"
				aria-label="关闭"
				onclick={requestClose}
				class="tap press grid size-7 shrink-0 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:text-label max-md:size-11"
			>
				<X class="size-3.5" aria-hidden="true" />
			</button>
		</header>

		<div class="min-h-0 flex-1 overflow-y-auto overscroll-contain px-2.5 py-2.5">
			{#if available.length > 0}
				<button
					type="button"
					onclick={toggleAll}
					class="press mb-1.5 inline-flex h-7 items-center gap-1.5 rounded-[7px] px-2 text-caption font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
				>
					{allChosen ? '取消全选' : `全选 ${available.length} 集`}
				</button>
			{/if}

			{#if episodes.length === 0}
				<p class="px-2.5 py-6 text-center text-caption text-label-3">这条线路没有可下载的集数</p>
			{/if}

			<div class="grid gap-0.5 sm:grid-cols-2">
				{#each episodes as episode, index (index)}
					{@const checked = chosen.has(index)}
					<button
						type="button"
						role="checkbox"
						aria-checked={episode.existing ? true : checked}
						aria-disabled={episode.existing}
						disabled={episode.existing || busy}
						onclick={() => toggle(index)}
						class="flex min-h-11 items-center gap-2.5 rounded-[9px] px-2.5 text-left transition-colors {episode.existing
							? 'cursor-default text-label-3'
							: 'text-label hover:bg-fill'}"
					>
						<span
							class="grid size-[18px] shrink-0 place-items-center rounded-[5px] transition-colors {episode.existing
								? 'bg-fill-3 text-label-3'
								: checked
									? 'bg-accent text-accent-label'
									: 'bg-transparent shadow-[inset_0_0_0_1.5px_var(--sep-strong)]'}"
							aria-hidden="true"
						>
							{#if episode.existing || checked}
								<Check size={11} weight="bold" />
							{/if}
						</span>
						<span class="truncate text-[12.5px]">{episode.label}</span>
						{#if episode.existing}
							<span class="ml-auto shrink-0 text-[10.5px] text-label-3">已在列表</span>
						{/if}
					</button>
				{/each}
			</div>
		</div>

		<footer
			class="flex items-center gap-2 border-t border-sep/60 px-4 py-3 pb-[max(0.75rem,var(--safe-bottom))]"
		>
			<p class="tnum min-w-0 flex-1 truncate text-caption text-label-3">
				{busy ? busyText : count === 0 ? '选择要下载的集数' : `已选 ${count} 集`}
			</p>
			<button
				type="button"
				disabled={busy || count === 0}
				onclick={confirm}
				class="press tap inline-flex h-8 items-center gap-1.5 rounded-[8px] bg-accent px-3 text-[12px] font-semibold text-accent-label transition-opacity disabled:opacity-40 max-md:h-11"
			>
				{#if busy}
					<CircleNotch size={13} weight="bold" class="animate-spin" aria-hidden="true" />
				{:else}
					<DownloadSimple size={13} weight="bold" aria-hidden="true" />
				{/if}
				{busy ? '处理中…' : buttonLabel}
			</button>
		</footer>
	</div>
</dialog>
