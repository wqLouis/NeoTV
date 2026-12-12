<script lang="ts">
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import { tick } from 'svelte';
	import { X } from 'phosphor-svelte';
	import { Check } from 'phosphor-svelte';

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
		onEpisodeSelect
	}: Props = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let bodyEl = $state<HTMLDivElement | null>(null);
	let episodesEl = $state<HTMLElement | null>(null);

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		const cleanup = enableLightDismissFallback(dialog);
		return cleanup;
	});

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		if (show) showDialog(dialog);
		else hideDialog(dialog);
	});

	/* The 选集 pill opens the same sheet, already scrolled to the grid. */
	$effect(() => {
		if (!show) return;
		const target = section === 'episodes' ? episodesEl : null;
		void tick().then(() => {
			if (!bodyEl) return;
			bodyEl.scrollTop = target ? Math.max(0, target.offsetTop - 8) : 0;
		});
	});
</script>

<dialog
	bind:this={dialogEl}
	data-sheet="trailing"
	closedby="any"
	aria-labelledby="player-settings-title"
	onclose={onClose}
	class="m-0 ml-auto h-[var(--app-h)] max-h-none w-[min(22rem,100%)] max-w-none overflow-hidden p-0"
>
	<div
		class="dark flex h-full flex-col border-l border-sep/70 bg-[var(--menu-bg)] text-label backdrop-blur-3xl"
	>
		<header class="flex items-center justify-between px-4 pt-4 pb-2">
			<h2 id="player-settings-title" class="text-[13px] font-semibold text-label">
				线路与播放设置
			</h2>
			<button
				type="button"
				class="press grid size-7 place-items-center rounded-full text-label-2 transition-colors hover:bg-fill hover:text-label"
				onclick={onClose}
				aria-label="关闭播放设置"
			>
				<X class="size-3.5" aria-hidden="true" />
			</button>
		</header>

		<div
			bind:this={bodyEl}
			class="min-h-0 flex-1 space-y-5 overflow-y-auto overscroll-contain px-4 pb-8"
		>
			<section>
				<h3 class="mb-2 text-[11px] font-semibold text-label-3">播放速度</h3>
				<div class="grid grid-cols-3 gap-1.5">
					{#each speedOptions as speed (speed)}
						<button
							type="button"
							aria-pressed={playbackRate === speed}
							class="press h-8 rounded-[8px] text-[12px] font-medium transition-colors
								{playbackRate === speed
								? 'bg-accent text-accent-label'
								: 'bg-fill text-label-2 hover:bg-fill-2 hover:text-label'}"
							onclick={() => onPlaybackRateChange(speed)}
						>
							{speed === 1 ? '正常' : `${speed}×`}
						</button>
					{/each}
				</div>
			</section>

			{#if availableSources.length > 0}
				<section>
					<h3 class="mb-2 text-[11px] font-semibold text-label-3">线路</h3>
					<ul class="space-y-1">
						{#each availableSources as source, index (source.source_code)}
							<li>
								<button
									type="button"
									aria-pressed={index === currentSourceIndex}
									onclick={() => onSourceChange?.(source)}
									class="flex h-8 w-full items-center gap-2 rounded-[8px] px-2.5 text-left text-[12.5px] transition-colors
										{index === currentSourceIndex
										? 'bg-accent font-medium text-accent-label'
										: 'text-label-2 hover:bg-fill hover:text-label'}"
								>
									<span class="min-w-0 flex-1 truncate">{source.source_name}</span>
									{#if index === currentSourceIndex}
										<Check size={12} weight="bold" class="text-accent-label" aria-hidden="true" />
									{/if}
								</button>
							</li>
						{/each}
					</ul>
				</section>
			{/if}

			{#if episodes.length > 0}
				<section bind:this={episodesEl}>
					<h3
						class="mb-2 flex items-baseline justify-between text-[11px] font-semibold text-label-3"
					>
						<span>选集</span>
						<span class="tnum font-normal text-label-3">{episodes.length} 集</span>
					</h3>
					<div class="grid grid-cols-4 gap-1.5">
						{#each episodes as episode, index (episode.url)}
							<button
								type="button"
								aria-pressed={index === currentEpisodeIndex}
								aria-label={`播放 ${episode.episode}`}
								class="press h-8 truncate rounded-[8px] px-1 text-[11.5px] transition-colors
									{index === currentEpisodeIndex
									? 'bg-accent text-accent-label'
									: 'bg-fill text-label-2 hover:bg-fill-2 hover:text-label'}"
								onclick={() => onEpisodeSelect(episode, index)}
							>
								{episode.episode}
							</button>
						{/each}
					</div>
				</section>
			{/if}
		</div>
	</div>
</dialog>
