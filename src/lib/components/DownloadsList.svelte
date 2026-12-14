<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { isTauri } from '@tauri-apps/api/core';
	import { SvelteMap } from 'svelte/reactivity';
	import {
		ArrowClockwise,
		DownloadSimple,
		FilmSlate,
		FolderOpen,
		MonitorPlay,
		Play,
		TrashSimple,
		WarningCircle,
		X
	} from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import { API_SITES } from '#lib/api/constants';
	import {
		DOWNLOAD_STATE_LABELS,
		downloadErrorMessage,
		isDownloadRunning,
		type DownloadItem,
		type DownloadState
	} from '#lib/api/downloads';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { modalStore } from '#lib/stores/modal.svelte';
	import { formatBytes, formatDuration, formatRelativeTime } from '#lib/utils/format';
	import { isAndroidHost, openFile, openFolder } from '#lib/utils/reveal';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Button from '#lib/ui/Button.svelte';

	/**
	 * The 下载 segment of 片库.
	 *
	 * `active` is the tab it is rendered under: nothing is polled unless that tab
	 * is the one on screen, and nothing is polled while the window is hidden.
	 * `document.visibilityState` is checked again on every tick, so a tab that
	 * was left open in the background resumes without a burst of stale reads.
	 */
	let { active = false }: { active?: boolean } = $props();

	/* `isTauri` is constant for the life of the app: the browser preview has no
	   filesystem to talk to, and says so instead of drawing dead controls. */
	const native = isTauri();
	/*
	 * Android keeps downloads inside the app's own storage. The host can hand a
	 * file to the system player, but there is no folder a file manager can show,
	 * so the screen explains that instead of drawing a dead button.
	 */
	const android = isAndroidHost();

	/** No push events exist on the Rust side, so the list is polled. */
	const POLL_INTERVAL = 1000;

	let timer: ReturnType<typeof setTimeout> | null = null;
	/** The first list has not arrived yet: draw the skeleton, never an empty slate. */
	let booted = $state(false);
	let busyId = $state<string | null>(null);
	/** Announced through a polite live region, never by moving focus. */
	let announcement = $state('');
	const previousStates = new SvelteMap<string, DownloadState>();

	const items = $derived(downloadsStore.items);
	const running = $derived(downloadsStore.runningCount);
	const totalSize = $derived(
		items.filter((item) => item.state === 'completed').reduce((sum, item) => sum + item.size, 0)
	);

	const summary = $derived.by(() => {
		/* The browser preview says it in the card below; a summary line here would
		   only repeat it. */
		if (!native) return '';
		if (downloadsStore.loading) return '正在读取下载列表…';
		if (downloadsStore.error && items.length === 0) return '无法读取下载列表';
		if (running > 0) return `${running} 个进行中 · 共 ${items.length} 个`;
		if (items.length > 0) {
			return android
				? `${items.length} 个 · ${formatBytes(totalSize)} · 保存在应用内`
				: `${items.length} 个 · ${formatBytes(totalSize)}`;
		}
		return android ? '下载的影片保存在应用内的存储中' : '下载的影片保存在本机视频文件夹';
	});

	const stateTone: Record<DownloadState, string> = {
		queued: 'text-label-2',
		downloading: 'text-accent-text',
		completed: 'text-label-2',
		failed: 'text-bad',
		cancelled: 'text-label-3'
	};

	function sourceLabel(code: string | null | undefined): string {
		if (!code) return '';
		if (code.startsWith('custom_')) return '自定义片源';
		return API_SITES[code]?.name ?? code;
	}

	function detailLine(item: DownloadItem): string {
		const line = [item.episode, sourceLabel(item.source)].filter(Boolean).join(' · ');
		return line || '在线视频';
	}

	function percentOf(item: DownloadItem): number | null {
		/* Before the playlist has been read there is no denominator, and "0%"
		   for a task that is already working would be a lie. */
		if (item.segments_total === 0) return null;
		return Math.round(Math.min(Math.max(item.progress, 0), 1) * 100);
	}

	function isVisible(): boolean {
		return typeof document === 'undefined' || document.visibilityState !== 'hidden';
	}

	function clearTimer() {
		if (timer !== null) clearTimeout(timer);
		timer = null;
	}

	/* A download that ends while the tab is open is worth saying out loud; the
	   row itself only changes colour, which a screen reader never sees. */
	function announceChanges() {
		for (const item of downloadsStore.items) {
			if (previousStates.get(item.id) !== item.state) {
				if (item.state === 'completed') announcement = `《${item.title}》已下载完成`;
				else if (item.state === 'failed') announcement = `《${item.title}》下载失败`;
			}
			previousStates.set(item.id, item.state);
		}
	}

	/*
	 * One polling loop for the life of the tab. It is set up here and torn down
	 * by the effect's cleanup, which runs when the segment is switched away from
	 * or the page unmounts — no interval survives either.
	 */
	$effect(() => {
		if (!active || !native) return;

		/*
		 * Only `active`/`native` are dependencies. Everything below touches the
		 * store, and `refresh()` both reads and writes its own `refreshing`
		 * flag: tracking those reads would re-run this effect on every poll,
		 * tearing down and re-arming the loop from a microtask and starving the
		 * renderer. `untrack` keeps the one-loop-per-tab contract literal.
		 */
		return untrack(() => {
			let stopped = false;

			const schedule = (delay: number) => {
				clearTimer();
				if (stopped || !isVisible()) return;
				timer = setTimeout(() => void tick(), delay);
			};

			const tick = async () => {
				timer = null;
				if (stopped) return;
				await downloadsStore.refresh();
				if (stopped) return;
				announceChanges();
				schedule(POLL_INTERVAL);
			};

			const onVisibilityChange = () => {
				if (isVisible()) void tick();
				else clearTimer();
			};

			const boot = async () => {
				await downloadsStore.refresh();
				booted = true;
				if (stopped) return;
				announceChanges();
				void downloadsStore.loadDirectory();
				schedule(POLL_INTERVAL);
			};

			document.addEventListener('visibilitychange', onVisibilityChange);
			void boot();

			return () => {
				stopped = true;
				clearTimer();
				document.removeEventListener('visibilitychange', onVisibilityChange);
			};
		});
	});

	async function retry() {
		await downloadsStore.refresh();
		announceChanges();
	}

	/* A refresh that lands after the tab was left must not touch it. */

	async function resumeTask(item: DownloadItem) {
		if (busyId) return;
		busyId = item.id;
		try {
			await downloadsStore.resume(item.id);
			toast.success('已恢复下载', { description: item.title });
		} catch (cause) {
			toast.error('无法恢复下载', { description: downloadErrorMessage(cause) });
		} finally {
			busyId = null;
		}
	}

	async function cancel(item: DownloadItem) {
		if (busyId) return;
		busyId = item.id;
		try {
			await downloadsStore.cancel(item.id);
			toast.success('已取消下载');
		} catch (cause) {
			toast.error('无法取消这个下载', { description: downloadErrorMessage(cause) });
			await downloadsStore.refresh();
		} finally {
			busyId = null;
		}
	}

	function confirmRemove(item: DownloadItem) {
		modalStore.show({
			title: '删除这个下载？',
			content: `《${item.title}》${item.episode ? ` ${item.episode}` : ''}的文件会从本机删除，之后需要重新下载。`,
			confirmText: '删除',
			cancelText: '取消',
			onConfirm: () => void remove(item)
		});
	}

	async function remove(item: DownloadItem) {
		if (busyId) return;
		busyId = item.id;
		try {
			await downloadsStore.remove(item.id);
			previousStates.delete(item.id);
			toast.success('已删除');
		} catch (cause) {
			toast.error('无法删除这个下载', { description: downloadErrorMessage(cause) });
			await downloadsStore.refresh();
		} finally {
			busyId = null;
		}
	}

	async function revealDirectory() {
		if (!downloadsStore.directory) await downloadsStore.loadDirectory();
		const path = downloadsStore.directory;
		if (!path) {
			toast.error('下载文件夹还没有准备好');
			return;
		}
		if (await openFolder(path)) return;
		/* The folder is app-private on Android and most phones have nothing that
		   opens one, so the message points at the list instead of at a path. */
		toast.error('无法打开文件夹', {
			description: android ? '下载保存在应用内部，点列表里的播放即可打开影片。' : path
		});
	}

	async function playDownload(item: DownloadItem) {
		if (!item.path) return;
		if (await openFile(item.path)) return;
		toast.error('无法打开文件', {
			description: android ? '这台设备上没有能播放这个文件的播放器。' : item.path
		});
	}
</script>

<p class="sr-only" role="status" aria-live="polite">{announcement}</p>

{#if !native}
	<EmptyState
		icon={MonitorPlay}
		title="下载需要在桌面客户端中使用"
		description="浏览器预览没有本机文件的访问权限。在桌面客户端里播放时点下载，影片会保存到视频文件夹。"
	/>
{:else}
	<div class="mb-3 flex items-center gap-2">
		<div class="min-w-0 flex-1">
			<p class="text-[11px] text-label-3">{summary}</p>
			<!-- An app-private path is noise on a phone; the badge above says where
			     the files are. -->
			{#if downloadsStore.directory && !android}
				<p
					class="mt-0.5 truncate font-mono text-[10px] text-label-3"
					title={downloadsStore.directory}
				>
					{downloadsStore.directory}
				</p>
			{/if}
		</div>
		{#if android}
			<span
				class="shrink-0 text-[11px] text-label-3"
				title="下载保存在应用的内部存储中，点列表里的播放即可打开"
			>
				应用内存储
			</span>
		{:else}
			<button
				type="button"
				onclick={revealDirectory}
				class="press control tap inline-flex h-[22px] shrink-0 items-center gap-1 rounded-[5px] px-2 text-[11px] text-label-2 transition-colors hover:text-label pointer-coarse:h-8 pointer-coarse:px-3"
			>
				<FolderOpen size={11} aria-hidden="true" />
				打开文件夹
			</button>
		{/if}
	</div>

	{#if !booted && items.length === 0}
		<p class="sr-only" role="status">正在读取下载列表</p>
		<ul class="space-y-1" aria-hidden="true">
			{#each [0, 1, 2] as row (row)}
				<li class="flex items-center gap-3 py-2.5">
					<div class="skeleton aspect-2/3 w-10 shrink-0 rounded-[5px]"></div>
					<div class="min-w-0 flex-1 space-y-2">
						<div class="skeleton h-3 w-2/5 rounded-full"></div>
						<div class="skeleton h-2.5 w-1/4 rounded-full"></div>
						<div class="skeleton h-[3px] w-full rounded-full"></div>
					</div>
				</li>
			{/each}
		</ul>
	{:else if downloadsStore.error && items.length === 0}
		<div
			class="mx-auto max-w-md rounded-[16px] border border-sep/60 bg-elev/40 px-5 py-10 text-center"
		>
			<div class="mx-auto mb-3 grid size-12 place-items-center rounded-full bg-fill-2 text-label-2">
				<WarningCircle size={22} aria-hidden="true" />
			</div>
			<h2 class="text-headline text-label">无法读取下载列表</h2>
			<p class="mx-auto mt-1 max-w-sm text-[12px] leading-relaxed text-label-2">
				{downloadsStore.error}
			</p>
			<button
				type="button"
				onclick={retry}
				class="press mt-4 inline-flex h-8 items-center rounded-[8px] bg-fill px-3 text-[12px] font-medium text-label hover:bg-fill-2 pointer-coarse:h-11 pointer-coarse:px-4"
			>
				重试
			</button>
		</div>
	{:else if items.length === 0}
		<EmptyState
			icon={DownloadSimple}
			title="还没有下载"
			description={android
				? '播放时点下载本集，影片会保存在应用内部，断网也能看；点列表里的播放即可打开。'
				: '播放时点下载本集，影片会保存到本机的视频文件夹，断网也能看。'}
		>
			{#snippet action()}
				<Button variant="primary" size="md" onclick={() => goto(resolve('/browse'))}>去浏览</Button>
			{/snippet}
		</EmptyState>
	{:else}
		{#if downloadsStore.error}
			<div
				class="mb-2 flex items-center gap-2 rounded-[10px] bg-fill/60 px-3 py-1.5 text-[11px] text-label-2"
			>
				<WarningCircle size={12} class="shrink-0 text-bad" aria-hidden="true" />
				<span class="min-w-0 flex-1 truncate">列表刷新失败：{downloadsStore.error}</span>
				<button
					type="button"
					onclick={retry}
					class="press tap shrink-0 rounded-[5px] px-1.5 py-0.5 text-[11px] font-medium text-label hover:bg-fill-2 pointer-coarse:py-1.5"
				>
					重试
				</button>
			</div>
		{/if}

		<ul class="divide-y divide-sep/60">
			{#each items as item (item.id)}
				{@const live = isDownloadRunning(item)}
				{@const percent = percentOf(item)}
				{@const busy = busyId === item.id}
				<li class="flex items-center gap-3 py-2.5">
					<div class="aspect-2/3 w-10 shrink-0 overflow-hidden rounded-[5px] bg-fill-2">
						{#if item.cover}
							<CachedImage
								src={item.cover}
								alt=""
								class="size-full object-cover"
								referer="https://movie.douban.com/"
							/>
						{:else}
							<!-- Same empty slot the poster component draws: a download started
							     from a bare address has no artwork to show. -->
							<div class="grid size-full place-items-center text-label-4" aria-hidden="true">
								<FilmSlate size={14} weight="light" />
							</div>
						{/if}
					</div>

					<div class="min-w-0 flex-1">
						<div class="flex items-baseline gap-2">
							<p
								class="min-w-0 flex-1 truncate text-[13px] font-medium text-label"
								title={item.title}
							>
								{item.title}
							</p>
							{#if item.state === 'downloading'}
								<span
									class="tnum w-10 shrink-0 text-right text-[10.5px] font-medium text-accent-text"
								>
									{percent === null ? '准备中' : `${percent}%`}
								</span>
							{/if}
						</div>

						<p class="mt-0.5 truncate text-[11px] text-label-3">{detailLine(item)}</p>

						<!-- The rail is always here, empty when nothing is moving, so a
						     progress update never changes the height of the row. -->
						<div class="mt-1.5 h-[3px]">
							{#if item.state === 'downloading'}
								{#if percent === null}
									<progress class="dl-bar" aria-label="{item.title} 下载进度"></progress>
								{:else}
									<progress
										class="dl-bar"
										value={percent}
										max={100}
										aria-label="{item.title} 下载进度"
										aria-valuetext="{percent}%"
									></progress>
								{/if}
							{/if}
						</div>

						<p class="mt-1 flex flex-wrap items-baseline gap-x-1.5 text-[10.5px] text-label-3">
							<span class="font-medium {stateTone[item.state]}">
								{DOWNLOAD_STATE_LABELS[item.state]}
							</span>
							{#if item.size > 0}
								<span class="tnum separator">{formatBytes(item.size)}</span>
							{/if}
							{#if item.duration}
								<span class="tnum separator">{formatDuration(item.duration)}</span>
							{/if}
							<span class="tnum separator">{formatRelativeTime(item.created_at * 1000)}</span>
						</p>

						{#if item.state === 'failed' && item.error}
							<p class="mt-1 line-clamp-2 text-[11px] leading-snug text-label-2">{item.error}</p>
						{/if}
					</div>

					<div class="flex shrink-0 items-center gap-1 pointer-coarse:gap-1.5">
						{#if live}
							<button
								type="button"
								disabled={busy}
								onclick={() => cancel(item)}
								aria-label="取消下载 {item.title}"
								title="取消下载"
								class="press grid size-8 place-items-center rounded-[7px] text-label-3 transition-colors hover:bg-fill hover:text-label disabled:opacity-35 pointer-coarse:size-11 pointer-coarse:rounded-[9px]"
							>
								<X size={12} weight="bold" class="pointer-coarse:size-[15px]" aria-hidden="true" />
							</button>
						{:else}
							{#if item.state === 'failed' || item.state === 'cancelled'}
								<button
									type="button"
									disabled={busy}
									onclick={() => resumeTask(item)}
									aria-label="恢复下载 {item.title}"
									title="恢复下载"
									class="press tap inline-flex h-8 shrink-0 items-center gap-1 rounded-[7px] bg-accent-soft px-2.5 text-[11px] font-medium text-accent-text transition-colors hover:bg-accent/22 disabled:opacity-35 pointer-coarse:h-11 pointer-coarse:px-3"
								>
									<ArrowClockwise size={12} weight="bold" aria-hidden="true" />
									<span>恢复</span>
								</button>
							{/if}
							{#if item.state === 'completed'}
								<!-- On a phone this is the row's primary action, so it carries its
								     name instead of a bare glyph. -->
								<button
									type="button"
									disabled={busy}
									onclick={() => playDownload(item)}
									aria-label="用系统播放器打开 {item.title}"
									title={android ? '用系统播放器打开' : '打开'}
									class={android
										? 'press tap inline-flex h-8 shrink-0 items-center gap-1 rounded-[7px] bg-fill/60 px-2.5 text-[11px] font-medium text-accent-text transition-colors hover:bg-fill-2 disabled:opacity-35 pointer-coarse:h-11 pointer-coarse:px-3'
										: 'press grid size-8 place-items-center rounded-[7px] text-label-3 transition-colors hover:bg-fill hover:text-label disabled:opacity-35 pointer-coarse:size-11 pointer-coarse:rounded-[9px]'}
								>
									<Play
										size={12}
										weight="fill"
										class={android ? 'size-[13px]' : 'pointer-coarse:size-[15px]'}
										aria-hidden="true"
									/>
									{#if android}
										<span>播放</span>
									{/if}
								</button>
							{/if}
							<button
								type="button"
								disabled={busy}
								onclick={() => confirmRemove(item)}
								aria-label="删除 {item.title}"
								title="删除"
								class="press grid size-8 place-items-center rounded-[7px] text-label-3 transition-colors hover:bg-fill hover:text-bad disabled:opacity-35 pointer-coarse:size-11 pointer-coarse:rounded-[9px]"
							>
								<TrashSimple size={12} class="pointer-coarse:size-[15px]" aria-hidden="true" />
							</button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	{/if}
{/if}

<style>
	/*
	 * Metadata reads as one line and wraps as a list: the separator belongs to
	 * the item that follows it, so a narrow row never ends on a dangling dot.
	 */
	.separator::before {
		content: '·';
		margin-right: 0.375rem;
		color: var(--label-4);
	}

	/*
	 * The progress element carries its own semantics, so the bar is one native
	 * element instead of a div that has to describe itself. Appearance is reset
	 * because a styled track and fill is the only way to say "amber" here.
	 * Indeterminate is the remux and the pre-plan window, where a percentage
	 * would be invented; it slides a short segment instead of freezing at zero.
	 *
	 * The fill is not transitioned: a progress bar moves in layout, and the poll
	 * already arrives once a second, so it ticks rather than glides — the design
	 * system's rule against animating width holds even here.
	 */
	.dl-bar {
		display: block;
		appearance: none;
		width: 100%;
		height: 3px;
		border: 0 solid;
		border-radius: 999px;
		overflow: clip;
		background: var(--fill-2);
		/* Positions the indeterminate segment in track units. */
		container-type: inline-size;
		--dl-fill: var(--accent);
		--dl-segment: 30%;
		--dl-duration: 1.6s;
	}

	.dl-bar::-webkit-progress-bar {
		background: transparent;
	}

	.dl-bar::-webkit-progress-value {
		background: var(--dl-fill);
		border-radius: 999px;
		animation: var(--dl-animation, revert-rule);
	}

	.dl-bar::-moz-progress-bar {
		background: var(--dl-fill);
		border-radius: 999px;
		animation: var(--dl-animation, revert-rule);
	}

	.dl-bar:indeterminate {
		--dl-animation: dl-slide var(--dl-duration) infinite linear;
	}

	/* Reduced motion keeps the segment (the state must still read as moving)
	   but slows it down instead of stopping it. */
	@media (prefers-reduced-motion: reduce) {
		.dl-bar {
			--dl-duration: 9s;
		}
	}

	@keyframes dl-slide {
		from,
		to {
			inline-size: var(--dl-segment);
			margin-right: auto;
		}
		from {
			translate: -100%;
		}
		to {
			translate: 100cqi;
		}
	}
</style>
