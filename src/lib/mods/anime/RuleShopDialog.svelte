<script lang="ts">
	import { untrack } from 'svelte';
	import { Check, ArrowClockwise, CloudArrowDown, WarningCircle } from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import Spinner from '#lib/ui/Spinner.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextField from '#lib/ui/TextField.svelte';
	import { animeApi, describeAnimeError, isDesktop, toAnimeError } from './api';
	import { animeRulesStore } from './rules.svelte';
	import { formatDay } from './format';
	import {
		DEFAULT_REPO_URL,
		MIRRORS,
		type AnimeError,
		type Mirror,
		type RepoCatalog
	} from './types';

	let { open = $bindable(false) }: { open?: boolean } = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let repoUrl = $state(DEFAULT_REPO_URL);
	let mirror = $state<Mirror>('direct');
	let catalog = $state<RepoCatalog | null>(null);
	let loading = $state(false);
	let error = $state<AnimeError | null>(null);
	let installing = $state<string | null>(null);
	let updating = $state(false);
	/* One fetch per opening, not one per state change. */
	let primed = false;

	const described = $derived(describeAnimeError(error));
	const outdated = $derived(
		catalog?.entries.filter((entry) => entry.installed && entry.installedVersion !== entry.version)
			.length ?? 0
	);

	function normaliseMirror(value: string): Mirror {
		return MIRRORS.some((entry) => entry.value === value) ? (value as Mirror) : 'direct';
	}

	async function initialise() {
		if (!isDesktop()) {
			error = { code: 'not_desktop', message: '请在桌面应用中使用' };
			return;
		}
		loading = true;
		error = null;
		try {
			const settings = await animeApi.getSettings();
			repoUrl = settings.repoUrl || DEFAULT_REPO_URL;
			mirror = normaliseMirror(settings.mirror);
			catalog = await animeApi.catalog();
		} catch (cause) {
			error = toAnimeError(cause);
		} finally {
			loading = false;
		}
	}

	/** Persist the address/mirror, then read the catalogue through it. */
	async function reload() {
		if (loading || !isDesktop()) return;
		loading = true;
		error = null;
		try {
			const target = { repoUrl: repoUrl.trim() || DEFAULT_REPO_URL, mirror };
			await animeApi.setSettings(target);
			repoUrl = target.repoUrl;
			catalog = await animeApi.catalog(target);
		} catch (cause) {
			error = toAnimeError(cause);
		} finally {
			loading = false;
		}
	}

	async function install(name: string) {
		if (installing || updating) return;
		installing = name;
		try {
			const saved = await animeApi.installRule(name, { repoUrl, mirror });
			await animeRulesStore.refresh();
			if (catalog) {
				catalog = {
					...catalog,
					entries: catalog.entries.map((entry) =>
						entry.name === name
							? { ...entry, installed: true, installedVersion: saved.rule.version }
							: entry
					)
				};
			}
			toast.success(`已安装 ${name}`, { description: `版本 ${saved.rule.version || '未知'}` });
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error(`无法安装 ${name}`, { description: describeAnimeError(failure).title });
		} finally {
			installing = null;
		}
	}

	async function updateAll() {
		if (updating || loading) return;
		updating = true;
		try {
			const updated = await animeApi.updateAll({ repoUrl, mirror });
			await animeRulesStore.refresh();
			try {
				catalog = await animeApi.catalog({ repoUrl, mirror });
			} catch {
				/* The catalogue refresh is cosmetic; the rules did update. */
			}
			toast.success(updated.length > 0 ? `已更新 ${updated.length} 条规则` : '规则已是最新');
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('更新失败', { description: describeAnimeError(failure).title });
		} finally {
			updating = false;
		}
	}

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		return enableLightDismissFallback(dialog);
	});

	$effect(() => {
		const dialog = dialogEl;
		if (!dialog) return;
		if (open) showDialog(dialog);
		else hideDialog(dialog);
	});

	$effect(() => {
		if (!open) {
			primed = false;
			return;
		}
		if (primed) return;
		primed = true;
		untrack(() => void initialise());
	});
</script>

<dialog
	bind:this={dialogEl}
	data-sheet="bottom"
	closedby="any"
	aria-labelledby="anime-shop-title"
	onclose={() => (open = false)}
	class="m-0 mt-auto max-h-[calc(var(--app-h)*0.9)] w-full max-w-none lg:m-auto lg:w-[min(40rem,calc(var(--app-w)-3rem))]"
>
	<div
		class="flex max-h-[calc(var(--app-h)*0.9)] flex-col overflow-hidden rounded-t-[20px] border-t border-sep bg-elev text-label shadow-float lg:max-h-[min(44rem,calc(var(--app-h)-4rem))] lg:rounded-[16px] lg:border"
	>
		<header class="flex items-start gap-3 px-5 pt-4 pb-3">
			<div class="min-w-0 flex-1">
				<h2 id="anime-shop-title" class="text-headline text-label">规则库</h2>
				<p class="mt-0.5 truncate text-[11px] text-label-3">
					从 Kazumi 兼容仓库安装规则，装好就能搜索
				</p>
			</div>
			<button
				type="button"
				onclick={() => (open = false)}
				class="press h-8 shrink-0 rounded-full bg-accent px-4 text-[12.5px] font-semibold text-accent-label"
			>
				完成
			</button>
		</header>

		<div
			class="custom-scroll min-h-0 flex-1 overflow-y-auto px-5 pt-1 pb-[max(1.25rem,var(--safe-bottom))]"
		>
			<div class="grid gap-2 sm:grid-cols-[minmax(0,1fr)_8.5rem] sm:items-end">
				<TextField
					bind:value={repoUrl}
					label="规则仓库"
					type="url"
					inputmode="url"
					placeholder={DEFAULT_REPO_URL}
					onsubmit={() => void reload()}
				/>
				<div class="flex min-w-0 flex-col gap-1">
					<span class="text-footnote font-medium text-label-2">镜像</span>
					<Select
						bind:value={mirror}
						options={MIRRORS.map((entry) => ({ value: entry.value, label: entry.label }))}
						label="下载镜像"
					/>
				</div>
			</div>

			<div class="mt-3 flex flex-wrap items-center gap-2">
				<button
					type="button"
					onclick={() => void reload()}
					disabled={loading}
					class="press tap inline-flex h-9 items-center gap-1.5 rounded-full border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label disabled:opacity-40"
				>
					{#if loading}
						<Spinner class="size-3.5" label="正在载入规则库" />
					{:else}
						<CloudArrowDown size={13} aria-hidden="true" />
					{/if}
					载入目录
				</button>
				<button
					type="button"
					onclick={() => void updateAll()}
					disabled={updating || loading || !catalog}
					class="press tap inline-flex h-9 items-center gap-1.5 rounded-full border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label disabled:opacity-40"
				>
					{#if updating}
						<Spinner class="size-3.5" label="正在更新规则" />
					{:else}
						<ArrowClockwise size={13} aria-hidden="true" />
					{/if}
					{updating ? '正在更新…' : '全部更新'}
				</button>
				{#if outdated > 0 && !updating}
					<span class="ml-auto text-[11px] text-label-3">{outdated} 条可更新</span>
				{/if}
			</div>

			{#if error}
				<div
					class="mt-4 flex items-start gap-2.5 rounded-[12px] border border-sep/60 bg-fill/40 px-3.5 py-3"
				>
					<WarningCircle size={15} class="mt-px shrink-0 text-bad" aria-hidden="true" />
					<div class="min-w-0 flex-1">
						<p class="text-[12px] font-medium text-label">{described.title}</p>
						<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">{described.detail}</p>
						<button
							type="button"
							onclick={() => void (catalog ? reload() : initialise())}
							class="press mt-2 h-8 rounded-full bg-fill px-3 text-[11.5px] font-medium text-label hover:bg-fill-2"
						>
							重试
						</button>
					</div>
				</div>
			{/if}

			{#if loading && !catalog}
				<ul class="mt-4 divide-y divide-sep/60 overflow-hidden rounded-[16px] border border-sep/60">
					{#each ['a', 'b', 'c', 'd', 'e'] as key (key)}
						<li class="flex items-center gap-3 px-4 py-3.5">
							<div class="min-w-0 flex-1 space-y-2">
								<div class="skeleton h-3 w-2/5 rounded-full"></div>
								<div class="skeleton h-2.5 w-1/4 rounded-full"></div>
							</div>
							<div class="skeleton h-8 w-16 rounded-full"></div>
						</li>
					{/each}
				</ul>
			{:else if catalog}
				<div class="mt-4 flex items-baseline justify-between">
					<h3 class="text-caption font-semibold text-label-2">仓库规则</h3>
					<p class="text-[10.5px] text-label-3">
						{catalog.entries.length} 条 · {MIRRORS.find((entry) => entry.value === mirror)?.label ??
							'直连'}
					</p>
				</div>
				{#if catalog.entries.length === 0}
					<p
						class="mt-2 rounded-[12px] border border-sep/60 bg-fill/40 px-3.5 py-3 text-[11.5px] leading-relaxed text-label-3"
					>
						这个仓库里没有规则。确认地址指向 Kazumi 规则仓库的 <code class="font-mono">
							index.json
						</code> 所在目录。
					</p>
				{:else}
					<ul
						class="mt-2 divide-y divide-sep/60 overflow-hidden rounded-[16px] border border-sep/60 bg-elev/40"
					>
						{#each catalog.entries as entry (entry.name)}
							{@const needsUpdate = entry.installed && entry.installedVersion !== entry.version}
							<li class="flex min-h-12 items-center gap-3 px-4 py-2.5">
								<div class="min-w-0 flex-1">
									<div class="flex min-w-0 items-center gap-1.5">
										<p class="truncate text-[12.5px] font-medium text-label">{entry.name}</p>
										<span
											class="tnum shrink-0 rounded-full bg-fill px-1.5 py-px text-[10px] text-label-3"
										>
											v{entry.version || '?'}
										</span>
										{#if needsUpdate}
											<span
												class="shrink-0 rounded-full bg-accent-soft px-1.5 py-px text-[10px] font-medium text-accent-text"
											>
												可更新
											</span>
										{/if}
										{#if entry.antiCrawlerEnabled}
											<span
												class="hidden shrink-0 rounded-full bg-fill px-1.5 py-px text-[10px] text-label-3 sm:inline"
											>
												需验证
											</span>
										{/if}
									</div>
									<p class="mt-0.5 truncate text-[10.5px] text-label-3">
										{entry.installed
											? `已安装 ${entry.installedVersion ?? '未知版本'}`
											: `更新于 ${formatDay(entry.lastUpdate) || '未知时间'}`}
									</p>
								</div>

								{#if installing === entry.name}
									<Spinner class="size-4 shrink-0 text-label-3" label={`正在安装 ${entry.name}`} />
								{:else if entry.installed && !needsUpdate}
									<span
										class="inline-flex shrink-0 items-center gap-1 text-[11px] font-medium text-label-3"
									>
										<Check size={11} weight="bold" aria-hidden="true" />
										已安装
									</span>
								{:else}
									<button
										type="button"
										onclick={() => void install(entry.name)}
										disabled={Boolean(installing) || updating}
										class="press tap inline-flex h-9 shrink-0 items-center rounded-full border px-3.5 text-[11.5px] font-medium transition-colors disabled:opacity-40 {needsUpdate
											? 'border-transparent bg-accent-soft text-accent-text'
											: 'border-sep bg-fill/60 text-label hover:bg-fill-2'}"
									>
										{needsUpdate ? '更新' : '安装'}
									</button>
								{/if}
							</li>
						{/each}
					</ul>
				{/if}
			{/if}
		</div>
	</div>
</dialog>
