<script lang="ts">
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import { scrollEdge } from '#lib/actions/scroll-edge';
	import { tick } from 'svelte';
	import { Check, DownloadSimple, X } from 'phosphor-svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import { settingsStore, type FitMode } from '#lib/stores/settings.svelte';

	interface Episode {
		episode: string;
		url: string;
	}

	interface Source {
		source_code: string;
		source_name: string;
		[key: string]: unknown;
	}

	interface Props {
		show: boolean;
		section?: 'top' | 'episodes';
		playbackRate: number;
		availableSources: Source[];
		currentSourceIndex?: number;
		episodes: Episode[];
		currentEpisodeIndex: number;
		speedOptions: readonly number[];
		onClose: () => void;
		onPlaybackRateChange: (rate: number) => void;
		onSourceChange?: (source: Source) => void;
		onEpisodeSelect: (episode: Episode, index: number) => void;
		onDownload?: () => void;
		downloadStarted?: boolean;
	}

	let {
		show,
		section = 'top',
		playbackRate,
		availableSources,
		currentSourceIndex = 0,
		episodes,
		currentEpisodeIndex,
		speedOptions,
		onClose,
		onPlaybackRateChange,
		onSourceChange,
		onEpisodeSelect,
		onDownload,
		downloadStarted = false
	}: Props = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let bodyEl = $state<HTMLDivElement | null>(null);
	let episodesEl = $state<HTMLElement | null>(null);
	let bodyEdges = $state({ start: false, end: false });

	/* The sheet writes the setting itself: no props, and 设置 always agrees. */
	const FIT_OPTIONS: { value: FitMode; label: string }[] = [
		{ value: 'contain', label: '适应' },
		{ value: 'cover', label: '裁切' },
		{ value: 'fill', label: '拉伸' }
	];

	const speeds = $derived(
		speedOptions.map((speed) => ({
			value: String(speed),
			label: speed === 1 ? '正常' : `${speed}×`
		}))
	);

	/* What the sheet is currently talking about, under its title. */
	const metaLine = $derived(
		[availableSources[currentSourceIndex]?.source_name, episodes[currentEpisodeIndex]?.episode]
			.filter(Boolean)
			.join(' · ')
	);

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		return enableLightDismissFallback(dialog);
	});

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		if (show) {
			showDialog(dialog);
			/* Park focus on the panel: opening the sheet must not land an Enter key
			   on 关闭 five pixels later. Tab still reaches every control. */
			dialog.querySelector<HTMLElement>('[data-panel]')?.focus({ preventScroll: true });
		} else {
			hideDialog(dialog);
		}
	});

	/*
	 * 选集 opens this same sheet already on the grid, with the episode that is
	 * playing in view — a sixty-episode run must not open at 第1集 and make the
	 * viewer hunt for their place. Rectangles, not offsetTop: the section's
	 * offsetParent is the panel, not the scroll body.
	 */
	$effect(() => {
		if (!show) return;
		const target = section === 'episodes' ? episodesEl : null;
		void tick().then(() => {
			if (!bodyEl) return;
			if (!target) {
				bodyEl.scrollTop = 0;
				return;
			}

			const bodyBox = bodyEl.getBoundingClientRect();
			bodyEl.scrollTop += target.getBoundingClientRect().top - bodyBox.top - 12;

			/* Bring the live episode fully into view, with a row of breathing room. */
			const current = episodesEl?.querySelector<HTMLElement>('[aria-pressed="true"]');
			if (!current) return;
			const cellBox = current.getBoundingClientRect();
			const room = 16;
			if (cellBox.bottom > bodyBox.bottom - room) {
				bodyEl.scrollTop += cellBox.bottom - bodyBox.bottom + room;
			} else if (cellBox.top < bodyBox.top + room) {
				bodyEl.scrollTop += cellBox.top - bodyBox.top - room;
			}
		});
	});
</script>

<!-- No `flex` here: a `display` utility on the <dialog> itself outranks the UA
     `dialog:not([open]) { display: none }` rule, so the sheet stayed painted —
     its header and speed chips sat on top of the video while closed. The panel
     inside owns the layout. -->
<dialog
	bind:this={dialogEl}
	class="sheet overflow-hidden rounded-[18px] p-0"
	data-sheet="trailing"
	closedby="any"
	aria-labelledby="player-settings-title"
	onclose={onClose}
>
	<div
		class="dark relative flex min-h-0 flex-col rounded-[18px] bg-[var(--menu-bg)] text-label backdrop-blur-3xl outline-none"
		data-panel
		tabindex="-1"
	>
		<header class="flex items-start gap-3 px-4 pt-4 pb-3">
			<div class="min-w-0 flex-1">
				<h2 id="player-settings-title" class="text-[13px] font-semibold text-label">
					线路与播放设置
				</h2>
				{#if metaLine}
					<p class="mt-0.5 truncate text-[11px] text-label-3">{metaLine}</p>
				{/if}
			</div>
			{#if onDownload}
				<!-- The film's one action lives beside the sheet's close, not in a row of
				     header chips that all reopen this same panel. -->
				<button
					type="button"
					class="tap press grid size-7 shrink-0 place-items-center rounded-full text-label-2 transition-colors hover:bg-fill hover:text-label"
					onclick={onDownload}
					aria-label={downloadStarted ? '本集已加入下载，打开下载列表' : '下载本集'}
					title={downloadStarted ? '已加入下载' : '下载本集'}
				>
					{#if downloadStarted}
						<Check class="size-3.5 text-accent" weight="bold" aria-hidden="true" />
					{:else}
						<DownloadSimple class="size-3.5" aria-hidden="true" />
					{/if}
				</button>
			{/if}
			<button
				type="button"
				class="tap press grid size-7 shrink-0 place-items-center rounded-full text-label-2 transition-colors hover:bg-fill hover:text-label"
				onclick={onClose}
				aria-label="关闭播放设置"
			>
				<X class="size-3.5" aria-hidden="true" />
			</button>
		</header>

		<div
			bind:this={bodyEl}
			class="sheet-body min-h-0 flex-1 space-y-5 overflow-y-auto overscroll-contain px-4 pb-4 outline-none"
			class:fade-top={bodyEdges.start}
			class:fade-bottom={bodyEdges.end}
			use:scrollEdge={{ onchange: (state) => (bodyEdges = state) }}
		>
			<section aria-labelledby="player-speed-title">
				<h3 id="player-speed-title" class="mb-2 text-[11px] font-semibold text-label-3">
					播放速度
				</h3>
				<SegmentedControl
					label="播放速度"
					size="sm"
					class="w-full [&_button]:px-1"
					options={speeds}
					value={String(playbackRate)}
					onchange={(next) => onPlaybackRateChange(Number(next))}
				/>
			</section>

			<section aria-labelledby="player-fit-title">
				<h3 id="player-fit-title" class="mb-2 text-[11px] font-semibold text-label-3">画面</h3>
				<SegmentedControl
					label="画面"
					size="sm"
					class="w-full"
					options={FIT_OPTIONS}
					value={settingsStore.fit}
					onchange={(next) => settingsStore.setFit(next)}
				/>
			</section>

			{#if availableSources.length > 0}
				<!-- Amber marks playback and selection, never a whole block of chrome: the
				     live line is a tint plus a check, while the episode cell is the one place
				     the accent is painted solid, because it answers "where am I". -->
				<section aria-labelledby="player-sources-title">
					<div class="mb-2 flex items-baseline justify-between">
						<h3 id="player-sources-title" class="text-[11px] font-semibold text-label-3">线路</h3>
						<span class="tnum text-[11px] font-normal text-label-3">
							{availableSources.length} 条
						</span>
					</div>
					<ul
						class="divide-y divide-sep/60 overflow-hidden rounded-[14px] border border-sep/60 bg-elev/40"
					>
						{#each availableSources as source, index (`${index}-${source.source_code}`)}
							<li>
								<button
									type="button"
									aria-pressed={index === currentSourceIndex}
									onclick={() => onSourceChange?.(source)}
									class="press flex min-h-10 w-full items-center gap-2 px-3.5 text-left transition-colors pointer-coarse:min-h-11
										{index === currentSourceIndex
										? 'bg-accent-soft text-label'
										: 'text-label-2 hover:bg-fill hover:text-label'}"
								>
									<span
										class="min-w-0 flex-1 truncate text-[12.5px] {index === currentSourceIndex
											? 'font-semibold'
											: ''}"
									>
										{source.source_name}
									</span>
									{#if index === currentSourceIndex}
										<Check
											size={13}
											weight="bold"
											class="shrink-0 text-accent-text"
											aria-hidden="true"
										/>
									{/if}
								</button>
							</li>
						{/each}
					</ul>
				</section>
			{/if}

			{#if episodes.length > 0}
				<section bind:this={episodesEl} aria-labelledby="player-episodes-title">
					<div class="mb-2 flex items-baseline justify-between">
						<h3 id="player-episodes-title" class="text-[11px] font-semibold text-label-3">选集</h3>
						<span class="tnum text-[11px] font-normal text-label-3">
							{episodes.length} 集
						</span>
					</div>
					<div class="rounded-[14px] border border-sep/60 bg-elev/40 p-1.5">
						<div class="grid grid-cols-4 gap-1">
							{#each episodes as episode, index (episode.url)}
								<button
									type="button"
									aria-pressed={index === currentEpisodeIndex}
									aria-label={`播放 ${episode.episode}`}
									class="press tnum h-9 truncate rounded-[9px] px-1 text-[11.5px] transition-colors pointer-coarse:h-11
										{index === currentEpisodeIndex
										? 'bg-accent font-semibold text-accent-label'
										: 'font-medium text-label-2 hover:bg-fill-2 hover:text-label'}"
									onclick={() => onEpisodeSelect(episode, index)}
								>
									{episode.episode}
								</button>
							{/each}
						</div>
					</div>
				</section>
			{/if}
		</div>
	</div>
</dialog>

<style>
	/*
	 * A floating panel, not a plate welded to the window edge: it sits one
	 * gutter inside the cutout, the rounded corner arc and the safe area, and
	 * hugs its content so two lines of speed options never leave an empty
	 * full-height sheet over the film. The menu material and elevation belong
	 * to the sheet itself, so the ring survives the scroll area inside.
	 */
	.sheet {
		--sheet-top: max(0.75rem, var(--safe-top), var(--corner-safe));

		/*
		 * A column, so the panel can be shorter than its content and let the body
		 * scroll. A `display` on a <dialog> outranks the UA's closed rule, hence
		 * the explicit pair below: without it the sheet stays painted while shut.
		 */
		display: flex;
		flex-direction: column;
		--sheet-right: max(0.75rem, var(--safe-right), var(--corner-safe));
		--sheet-bottom: max(0.75rem, var(--safe-bottom), var(--corner-safe));

		inset: var(--sheet-top) var(--sheet-right) auto auto;
		margin: 0;
		height: auto;
		width: min(23rem, calc(100% - var(--sheet-right) - 0.75rem));
		max-width: none;
		/* `--app-h`, not `100dvh`: the app zooms the root for 界面缩放, so a raw
		   viewport unit would overshoot the visible height by exactly that zoom. */
		max-height: calc(var(--app-h) - var(--sheet-top) - var(--sheet-bottom));
		background: transparent;
		box-shadow: var(--elevation-menu);
	}

	.sheet:not([open]) {
		display: none;
	}

	.sheet:modal {
		overflow: hidden;
	}

	/*
	 * Scrolling past 选集 would otherwise slice a row against the header. The
	 * scroll edge dissolves the first 24px instead — the mask only appears once
	 * the body has actually scrolled (`scrollEdge`), so a short list keeps a
	 * clean top.
	 */
	.sheet-body.fade-top {
		-webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 1.5rem);
		mask-image: linear-gradient(to bottom, transparent 0, #000 1.5rem);
	}

	.sheet-body.fade-bottom {
		-webkit-mask-image: linear-gradient(to top, transparent 0, #000 1.5rem);
		mask-image: linear-gradient(to top, transparent 0, #000 1.5rem);
	}

	.sheet-body.fade-top.fade-bottom {
		-webkit-mask-image: linear-gradient(
			to bottom,
			transparent 0,
			#000 1.5rem,
			#000 calc(100% - 1.5rem),
			transparent 100%
		);
		mask-image: linear-gradient(
			to bottom,
			transparent 0,
			#000 1.5rem,
			#000 calc(100% - 1.5rem),
			transparent 100%
		);
	}
</style>
