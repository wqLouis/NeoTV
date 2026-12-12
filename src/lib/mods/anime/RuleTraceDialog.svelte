<script lang="ts">
	import { untrack } from 'svelte';
	import { WarningCircle, Play, CheckCircle } from 'phosphor-svelte';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import Spinner from '#lib/ui/Spinner.svelte';
	import TextField from '#lib/ui/TextField.svelte';
	import { animeApi, describeAnimeError, toAnimeError } from './api';
	import { clampText } from './format';
	import type { AnimeError, RuleEntry, SearchTrace } from './types';

	let {
		open = $bindable(false),
		rule = null,
		keyword = ''
	}: {
		open?: boolean;
		rule?: RuleEntry | null;
		keyword?: string;
	} = $props();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	let term = $state('');
	let trace = $state<SearchTrace | null>(null);
	let error = $state<AnimeError | null>(null);
	let loading = $state(false);
	let primed = false;
	let token = 0;

	const described = $derived(describeAnimeError(error));

	async function run() {
		const cleaned = term.trim();
		if (!rule || !cleaned || loading) return;
		const request = ++token;
		loading = true;
		error = null;
		trace = null;
		try {
			const result = await animeApi.trace(rule.id, cleaned);
			if (request === token) trace = result;
		} catch (cause) {
			if (request === token) error = toAnimeError(cause);
		} finally {
			if (request === token) loading = false;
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
		untrack(() => {
			term = keyword.trim();
			trace = null;
			error = null;
			if (term) void run();
		});
	});
</script>

<dialog
	bind:this={dialogEl}
	data-sheet="bottom"
	closedby="any"
	aria-labelledby="anime-trace-title"
	onclose={() => (open = false)}
	class="m-0 mt-auto max-h-[calc(var(--app-h)*0.9)] w-full max-w-none lg:m-auto lg:w-[min(38rem,calc(var(--app-w)-3rem))]"
>
	<div
		class="flex max-h-[calc(var(--app-h)*0.9)] flex-col overflow-hidden rounded-t-[20px] border-t border-sep bg-elev text-label shadow-float lg:max-h-[min(42rem,calc(var(--app-h)-4rem))] lg:rounded-[16px] lg:border"
	>
		<header class="flex items-start gap-3 px-5 pt-4 pb-3">
			<div class="min-w-0 flex-1">
				<h2 id="anime-trace-title" class="text-headline text-label">测试规则</h2>
				<p class="mt-0.5 truncate text-[11px] text-label-3">
					{rule?.rule.name ?? ''} · 看规则抓到了什么、在哪一步停下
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
			<form
				class="flex items-end gap-2"
				onsubmit={(event) => {
					event.preventDefault();
					void run();
				}}
			>
				<div class="min-w-0 flex-1">
					<TextField bind:value={term} label="关键词" placeholder="比如 芙莉莲" />
				</div>
				<button
					type="submit"
					disabled={loading || !term.trim()}
					class="press inline-flex h-9 shrink-0 items-center gap-1.5 rounded-full bg-accent px-4 text-[12px] font-semibold text-accent-label disabled:opacity-40"
				>
					{#if loading}
						<Spinner class="size-3.5" label="正在测试" />
					{:else}
						<Play size={12} weight="fill" aria-hidden="true" />
					{/if}
					运行
				</button>
			</form>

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
							onclick={() => void run()}
							class="press mt-2 h-8 rounded-full bg-fill px-3 text-[11.5px] font-medium text-label hover:bg-fill-2"
						>
							重试
						</button>
					</div>
				</div>
			{:else if loading}
				<div class="mt-6 space-y-2" aria-busy="true" aria-label="正在测试规则">
					<div class="skeleton h-3 w-2/5 rounded-full"></div>
					<div class="skeleton h-3 w-3/5 rounded-full"></div>
					<div class="skeleton h-3 w-1/2 rounded-full"></div>
				</div>
			{:else if trace}
				<div class="mt-4 flex items-center gap-2">
					<CheckCircle size={14} class="shrink-0 text-good" aria-hidden="true" />
					<p class="text-[12px] font-medium text-label">
						抓到 {trace.items.length} 个条目
					</p>
					<span class="rounded-full bg-fill px-1.5 py-px text-[10px] text-label-3">
						{trace.json ? 'JSON 接口' : 'HTML 页面'}
					</span>
				</div>

				{#if trace.diagnostics.length > 0}
					<ul class="mt-3 space-y-1">
						{#each trace.diagnostics as line, index (index)}
							<li class="flex gap-1.5 text-[11.5px] leading-relaxed text-label-2">
								<span class="mt-[7px] size-1 shrink-0 rounded-full bg-label-4" aria-hidden="true"
								></span>
								<span class="min-w-0 break-words">{line}</span>
							</li>
						{/each}
					</ul>
				{/if}

				{#if trace.items.length > 0}
					<ul
						class="mt-3 divide-y divide-sep/50 overflow-hidden rounded-[12px] border border-sep/60"
					>
						{#each trace.items.slice(0, 8) as item (item.source)}
							<li class="px-3.5 py-2">
								<p class="truncate text-[12px] text-label">{item.name}</p>
								<p class="mt-0.5 truncate font-mono text-[10px] text-label-3">{item.source}</p>
							</li>
						{/each}
					</ul>
					{#if trace.items.length > 8}
						<p class="mt-1.5 text-[10.5px] text-label-3">
							还有 {trace.items.length - 8} 个条目未列出
						</p>
					{/if}
				{/if}

				<details class="group mt-4 rounded-[12px] border border-sep/60 bg-fill/40">
					<summary
						class="flex min-h-11 cursor-pointer list-none items-center gap-2 px-3.5 text-[11.5px] font-medium text-label-2 [&::-webkit-details-marker]:hidden"
					>
						<span class="transition-transform group-open:rotate-90" aria-hidden="true">›</span>
						原始响应
						<span class="tnum ml-auto text-[10px] text-label-3">
							{trace.raw.length.toLocaleString('zh-CN')} 字符
						</span>
					</summary>
					<pre
						class="custom-scroll max-h-64 overflow-auto border-t border-sep/60 px-3.5 py-2.5 font-mono text-[10.5px] leading-relaxed break-all whitespace-pre-wrap text-label-2 select-text">{clampText(
							trace.raw,
							12000
						)}</pre>
				</details>
			{:else}
				<p class="mt-6 text-[11.5px] leading-relaxed text-label-3">
					输入关键词运行一次，就能看到规则请求到的页面结构、命中的条目和诊断信息。
				</p>
			{/if}
		</div>
	</div>
</dialog>
