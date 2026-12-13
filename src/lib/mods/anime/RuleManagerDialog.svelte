<script lang="ts">
	import { untrack } from 'svelte';
	import {
		Flask,
		FileArrowDown,
		FileArrowUp,
		Trash,
		Storefront,
		WarningCircle
	} from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import { modalStore } from '#lib/stores/modal.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import { animeApi, describeAnimeError, isDesktop, toAnimeError } from './api';
	import { animeRulesStore } from './rules.svelte';
	import { formatDay, modeSummary } from './format';
	import RuleTraceDialog from './RuleTraceDialog.svelte';
	import type { AnimeError, RuleEntry } from './types';

	let {
		open = $bindable(false),
		keyword = '',
		/** Opened straight on the import pane, from 设置 → 番剧. */
		importRequest = $bindable(false),
		onshop
	}: {
		open?: boolean;
		keyword?: string;
		importRequest?: boolean;
		/** The manager is out of room when no rule is installed; hand over to the shop. */
		onshop?: () => void;
	} = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let jsonMode = $state<'none' | 'import' | 'export'>('none');
	let jsonText = $state('');
	let jsonError = $state<AnimeError | null>(null);
	let jsonBusy = $state(false);
	let copied = $state(false);
	let busyId = $state<string | null>(null);
	let traceRule = $state<RuleEntry | null>(null);
	let traceOpen = $state(false);

	const jsonMessage = $derived(describeAnimeError(jsonError));

	function resetJson() {
		jsonMode = 'none';
		jsonError = null;
		copied = false;
	}

	async function toggle(entry: RuleEntry, value: boolean) {
		try {
			await animeRulesStore.setEnabled(entry.id, value);
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('无法切换规则', { description: describeAnimeError(failure).title });
		}
	}

	function confirmDelete(entry: RuleEntry) {
		modalStore.show({
			title: `删除「${entry.rule.name}」？`,
			content: '规则文件会从本地移除，随时可以从规则库重新安装。',
			confirmText: '删除',
			cancelText: '取消',
			onConfirm: () => void remove(entry)
		});
	}

	async function remove(entry: RuleEntry) {
		try {
			await animeRulesStore.remove(entry.id);
			toast.success(`已删除 ${entry.rule.name}`);
		} catch (cause) {
			const failure = toAnimeError(cause);
			toast.error('无法删除规则', { description: describeAnimeError(failure).title });
		}
	}

	async function copy(text: string) {
		try {
			await navigator.clipboard.writeText(text);
			copied = true;
			toast.success('已复制 JSON');
			return true;
		} catch {
			copied = false;
			toast.error('无法访问剪贴板', { description: '可以直接选中文本框里的内容复制。' });
			return false;
		}
	}

	async function exportRules(ids?: string[]) {
		if (jsonBusy) return;
		jsonBusy = true;
		jsonError = null;
		try {
			const json = await animeApi.exportRules(ids);
			jsonText = json;
			jsonMode = 'export';
			await copy(json);
		} catch (cause) {
			jsonMode = 'export';
			jsonError = toAnimeError(cause);
		} finally {
			jsonBusy = false;
		}
	}

	async function importRules() {
		if (jsonBusy) return;
		const text = jsonText.trim();
		if (!text) return;
		jsonBusy = true;
		jsonError = null;
		try {
			const saved = await animeApi.importRules(text);
			await animeRulesStore.refresh();
			jsonText = '';
			resetJson();
			toast.success(saved.length > 0 ? `已导入 ${saved.length} 条规则` : '没有导入任何规则');
		} catch (cause) {
			jsonError = toAnimeError(cause);
		} finally {
			jsonBusy = false;
		}
	}

	function startTrace(entry: RuleEntry) {
		traceRule = entry;
		traceOpen = true;
	}

	function openImport() {
		jsonMode = 'import';
		jsonText = '';
		jsonError = null;
		copied = false;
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
			untrack(() => {
				jsonMode = 'none';
				jsonText = '';
				jsonError = null;
				busyId = null;
			});
			return;
		}
		if (importRequest) {
			importRequest = false;
			untrack(() => openImport());
		}
		if (!isDesktop()) return;
		if (animeRulesStore.loading || animeRulesStore.loaded) return;
		untrack(() => void animeRulesStore.refresh());
	});
</script>

<dialog
	bind:this={dialogEl}
	data-sheet="bottom"
	closedby="any"
	aria-labelledby="anime-manager-title"
	onclose={() => (open = false)}
	class="m-0 mt-auto max-h-[calc(var(--app-h)*0.9)] w-full max-w-none lg:m-auto lg:w-[min(42rem,calc(var(--app-w)-3rem))]"
>
	<div
		class="flex max-h-[calc(var(--app-h)*0.9)] flex-col overflow-hidden rounded-t-[20px] border-t border-sep bg-elev text-label shadow-float lg:max-h-[min(46rem,calc(var(--app-h)-4rem))] lg:rounded-[16px] lg:border"
	>
		<header class="flex flex-wrap items-start gap-x-3 gap-y-2 px-5 pt-4 pb-3">
			<div class="min-w-0 flex-1">
				<h2 id="anime-manager-title" class="text-headline text-label">规则管理</h2>
				<p class="mt-0.5 truncate text-[11px] text-label-3">
					{animeRulesStore.enabled.length} / {animeRulesStore.rules.length} 条规则已启用
				</p>
			</div>
			<div class="flex shrink-0 items-center gap-1">
				<button
					type="button"
					onclick={openImport}
					class="press tap inline-flex h-8 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
				>
					<FileArrowDown size={13} aria-hidden="true" />
					导入
				</button>
				<button
					type="button"
					onclick={() => void exportRules()}
					disabled={jsonBusy || animeRulesStore.rules.length === 0}
					class="press tap inline-flex h-8 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label disabled:opacity-40"
				>
					<FileArrowUp size={13} aria-hidden="true" />
					导出
				</button>
				<button
					type="button"
					onclick={() => (open = false)}
					class="press h-8 shrink-0 rounded-full bg-accent px-4 text-[12.5px] font-semibold text-accent-label"
				>
					完成
				</button>
			</div>
		</header>

		<div
			class="custom-scroll min-h-0 flex-1 overflow-y-auto px-5 pt-1 pb-[max(1.25rem,var(--safe-bottom))]"
		>
			{#if jsonMode !== 'none'}
				<section class="mb-4 rounded-[14px] border border-sep/60 bg-fill/40 p-3">
					<div class="mb-2 flex items-center justify-between gap-2">
						<h3 class="text-[12px] font-semibold text-label">
							{jsonMode === 'import' ? '导入规则 JSON' : '规则 JSON'}
						</h3>
						<button
							type="button"
							onclick={resetJson}
							class="press h-7 rounded-full px-2 text-[11px] font-medium text-label-3 hover:text-label"
						>
							关闭
						</button>
					</div>
					<textarea
						bind:value={jsonText}
						spellcheck={false}
						aria-label={jsonMode === 'import' ? '粘贴规则 JSON' : '导出的规则 JSON'}
						placeholder={jsonMode === 'import'
							? '粘贴单条规则、规则数组，或 { "rules": [...] }'
							: ''}
						class="field custom-scroll h-40 w-full resize-none rounded-[10px] border-0 p-2.5 font-mono text-[11px] leading-relaxed text-label outline-none select-text"
					></textarea>
					{#if jsonError}
						<div class="mt-2 flex items-start gap-2">
							<WarningCircle size={13} class="mt-px shrink-0 text-bad" aria-hidden="true" />
							<div class="min-w-0">
								<p class="text-[11.5px] font-medium text-label">{jsonMessage.title}</p>
								<p class="mt-0.5 text-[10.5px] leading-relaxed text-label-3">
									{jsonMessage.detail}
								</p>
							</div>
						</div>
					{/if}
					<div class="mt-2.5 flex items-center gap-2">
						{#if jsonMode === 'import'}
							<button
								type="button"
								onclick={() => void importRules()}
								disabled={jsonBusy || !jsonText.trim()}
								class="press inline-flex h-9 items-center gap-1.5 rounded-full bg-accent px-4 text-[12px] font-semibold text-accent-label disabled:opacity-40"
							>
								{#if jsonBusy}
									<Spinner class="size-3.5" label="正在导入" />
								{/if}
								导入
							</button>
						{:else}
							<button
								type="button"
								onclick={() => void copy(jsonText)}
								class="press inline-flex h-9 items-center rounded-full border border-sep bg-elev px-3.5 text-[12px] font-medium text-label hover:bg-fill"
							>
								{copied ? '已复制' : '复制'}
							</button>
						{/if}
						<p class="text-[10.5px] text-label-3">
							{jsonMode === 'import' ? '未知字段会原样保留' : 'Kazumi 插件结构'}
						</p>
					</div>
				</section>
			{/if}

			{#if animeRulesStore.loading && !animeRulesStore.loaded}
				<div class="space-y-2" aria-busy="true" aria-label="正在载入规则">
					{#each ['a', 'b', 'c'] as key (key)}
						<div class="rounded-[14px] border border-sep/60 px-4 py-3.5">
							<div class="skeleton h-3 w-1/3 rounded-full"></div>
							<div class="skeleton mt-2 h-2.5 w-1/2 rounded-full"></div>
						</div>
					{/each}
				</div>
			{:else if animeRulesStore.rules.length === 0}
				<EmptyState
					icon={Storefront}
					title="还没有安装规则"
					description="规则决定去哪个站点搜索、怎么解析剧集。去规则库挑一条装上，就能开始搜番剧。"
				>
					{#snippet action()}
						<button
							type="button"
							onclick={() => {
								open = false;
								onshop?.();
							}}
							class="press h-9 rounded-full bg-accent px-4 text-[12.5px] font-semibold text-accent-label"
						>
							打开规则库
						</button>
					{/snippet}
				</EmptyState>
			{:else}
				<ul
					class="divide-y divide-sep/50 overflow-hidden rounded-[16px] border border-sep/60 bg-elev/40"
				>
					{#each animeRulesStore.rules as entry (entry.id)}
						<li class="px-4 py-3">
							<div class="flex items-start gap-3">
								<div class="min-w-0 flex-1">
									<div class="flex min-w-0 flex-wrap items-center gap-1.5">
										<p class="truncate text-[13px] font-medium text-label">{entry.rule.name}</p>
										<span
											class="tnum shrink-0 rounded-full bg-fill px-1.5 py-px text-[10px] text-label-3"
										>
											v{entry.rule.version || '?'}
										</span>
										{#if !entry.enabled}
											<span
												class="shrink-0 rounded-full bg-fill px-1.5 py-px text-[10px] text-label-3"
											>
												已停用
											</span>
										{/if}
									</div>
									<p class="mt-0.5 truncate text-[10.5px] text-label-3">
										{modeSummary(entry.rule)}
										{#if entry.updatedAt}
											· 更新于 {formatDay(entry.updatedAt)}
										{/if}
									</p>
								</div>
								<Switch
									checked={entry.enabled}
									label={`启用 ${entry.rule.name}`}
									onchange={(value) => void toggle(entry, value)}
								/>
							</div>

							<div class="mt-2 flex flex-wrap items-center gap-1.5">
								<button
									type="button"
									onclick={() => startTrace(entry)}
									class="press tap inline-flex h-8 items-center gap-1.5 rounded-full border border-sep bg-fill/60 px-2.5 text-[11px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
								>
									<Flask size={12} aria-hidden="true" />
									测试
								</button>
								<button
									type="button"
									onclick={() => {
										busyId = entry.id;
										void exportRules([entry.id]).finally(() => (busyId = null));
									}}
									disabled={jsonBusy}
									class="press tap inline-flex h-8 items-center gap-1.5 rounded-full border border-sep bg-fill/60 px-2.5 text-[11px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label disabled:opacity-40"
								>
									{#if busyId === entry.id}
										<Spinner class="size-3" label="正在导出" />
									{:else}
										<FileArrowUp size={12} aria-hidden="true" />
									{/if}
									导出
								</button>
								<button
									type="button"
									onclick={() => confirmDelete(entry)}
									class="press tap inline-flex h-8 items-center gap-1.5 rounded-full px-2.5 text-[11px] font-medium text-label-3 transition-colors hover:bg-fill hover:text-bad"
								>
									<Trash size={12} aria-hidden="true" />
									删除
								</button>
							</div>
						</li>
					{/each}
				</ul>
			{/if}
		</div>
	</div>
</dialog>

<RuleTraceDialog bind:open={traceOpen} rule={traceRule} {keyword} />
