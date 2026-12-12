<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import {
		CaretRight,
		DeviceMobile,
		MagnifyingGlass,
		SlidersHorizontal,
		Storefront,
		WarningCircle
	} from 'phosphor-svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import SearchField from '#lib/ui/SearchField.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import { animeApi, describeAnimeError, isDesktop, toAnimeError } from './api';
	import { animeRulesStore } from './rules.svelte';
	import { formatElapsed } from './format';
	import AnimeDetail from './AnimeDetail.svelte';
	import AnimePlayer from './AnimePlayer.svelte';
	import RuleManagerDialog from './RuleManagerDialog.svelte';
	import RuleShopDialog from './RuleShopDialog.svelte';
	import type { AnimeError, Road, RuleSearchOutcome, SearchItem } from './types';

	/* How many hits a rule card shows before it folds the rest. */
	const VISIBLE_HITS = 6;

	const desktop = isDesktop();

	let rootEl = $state<HTMLDivElement | null>(null);

	let shopOpen = $state(false);
	let managerOpen = $state(false);

	let keyword = $state('');
	let submitted = $state('');
	let outcomes = $state<RuleSearchOutcome[]>([]);
	let searching = $state(false);
	let searchError = $state<AnimeError | null>(null);
	let searchToken = 0;

	let detail = $state<{ item: SearchItem; ruleId: string; ruleName: string } | null>(null);
	let playback = $state<{
		roads: Road[];
		roadIndex: number;
		episodeIndex: number;
		ruleId: string;
		ruleName: string;
		title: string;
	} | null>(null);
	let played = $state<{ road: number; episode: number } | null>(null);

	const expanded = new SvelteSet<string>();
	const retrying = new SvelteSet<string>();

	/* Scroll position of the results, restored when the detail view closes. */
	let savedScroll = 0;
	/* True while a detail entry we pushed sits on the history stack. */
	let pushedDetail = false;

	/* URL params applied last, so an effect never re-opens what it just opened. */
	let appliedParams = '';

	const totalItems = $derived(outcomes.reduce((sum, outcome) => sum + outcome.items.length, 0));
	const hitRules = $derived(outcomes.filter((outcome) => outcome.items.length > 0).length);
	const failedRules = $derived(outcomes.filter((outcome) => outcome.error).length);
	const slowest = $derived(outcomes.reduce((max, outcome) => Math.max(max, outcome.elapsedMs), 0));
	const searchFailure = $derived(describeAnimeError(searchError));
	const searchReady = $derived(
		submitted !== '' && !searching && !searchError && outcomes.length > 0
	);
	const nothingEnabled = $derived(animeRulesStore.loaded && animeRulesStore.enabled.length === 0);
	/* A deep link only knows the rule id; the installed list knows its name. */
	const resolvedRuleName = $derived.by(() => {
		const current = detail;
		if (!current) return '';
		return (
			animeRulesStore.rules.find((entry) => entry.id === current.ruleId)?.rule.name ??
			current.ruleName
		);
	});

	/* ------------------------------------------------------------------ URL */

	function panelUrl(target: { q?: string; rule?: string; source?: string; name?: string }) {
		const params = ['type=anime'];
		if (target.q) params.push(`q=${encodeURIComponent(target.q)}`);
		if (target.rule && target.source) {
			params.push(`rule=${encodeURIComponent(target.rule)}`);
			params.push(`source=${encodeURIComponent(target.source)}`);
			if (target.name) params.push(`name=${encodeURIComponent(target.name)}`);
		}
		return resolve(`/browse?${params.join('&')}`);
	}

	function scroller(): HTMLElement | null {
		return rootEl?.closest('main') ?? null;
	}

	async function restoreScroll() {
		await tick();
		const el = scroller();
		if (el && savedScroll > 0) el.scrollTop = savedScroll;
	}

	/**
	 * URL → view. Opening a result pushes a history entry, so the system back
	 * gesture and the in-view 返回 button do the same thing.
	 */
	async function applyParams(search: string) {
		if (search === appliedParams) return;
		appliedParams = search;
		const params = new URLSearchParams(search);
		const rule = params.get('rule') ?? '';
		const source = params.get('source') ?? '';
		const name = params.get('name') ?? '';
		const q = params.get('q') ?? '';
		if (q && q !== keyword) keyword = q;

		if (rule && source) {
			if (detail && detail.ruleId === rule && detail.item.source === source) return;
			const known =
				outcomes.find((outcome) => outcome.ruleId === rule)?.ruleName ??
				animeRulesStore.rules.find((entry) => entry.id === rule)?.rule.name ??
				rule;
			played = null;
			detail = { item: { name: name || source, source }, ruleId: rule, ruleName: known };
			return;
		}

		if (detail) {
			detail = null;
			played = null;
			pushedDetail = false;
			await restoreScroll();
		}
	}

	$effect(() => {
		const search = page.url.search;
		untrack(() => void applyParams(search));
	});

	onMount(() => {
		if (!desktop) return;
		void animeRulesStore.refresh();
	});

	/* --------------------------------------------------------------- search */

	async function runSearch(term: string) {
		const cleaned = term.trim();
		if (!cleaned || !desktop) return;
		keyword = cleaned;
		submitted = cleaned;
		outcomes = [];
		searchError = null;
		expanded.clear();

		if (nothingEnabled) {
			searching = false;
			return;
		}

		const request = ++searchToken;
		searching = true;
		try {
			const result = await animeApi.search(
				cleaned,
				animeRulesStore.enabledIds.length > 0 ? animeRulesStore.enabledIds : undefined
			);
			if (request !== searchToken) return;
			if (request !== searchToken) return;
			/* Usable rules first: a failing rule never pushes results down. */
			outcomes = [...result].sort((a, b) => {
				const rank = (outcome: RuleSearchOutcome) =>
					outcome.error ? 2 : outcome.items.length === 0 ? 1 : 0;
				return rank(a) - rank(b) || a.ruleName.localeCompare(b.ruleName, 'zh-Hans-CN');
			});
		} catch (cause) {
			if (request !== searchToken) return;
			searchError = toAnimeError(cause);
		} finally {
			if (request === searchToken) searching = false;
		}
	}

	function patchOutcome(
		ruleId: string,
		patch: Partial<Pick<RuleSearchOutcome, 'items' | 'error' | 'elapsedMs'>>
	) {
		outcomes = outcomes.map((outcome) =>
			outcome.ruleId === ruleId ? { ...outcome, ...patch } : outcome
		);
	}

	/** One rule's failure must not cost the others their results. */
	async function retryRule(outcome: RuleSearchOutcome) {
		if (retrying.has(outcome.ruleId) || !submitted) return;
		retrying.add(outcome.ruleId);
		const started = performance.now();
		try {
			const items = await animeApi.ruleSearch(outcome.ruleId, submitted);
			patchOutcome(outcome.ruleId, {
				items,
				error: null,
				elapsedMs: performance.now() - started
			});
		} catch (cause) {
			patchOutcome(outcome.ruleId, {
				error: toAnimeError(cause),
				elapsedMs: performance.now() - started
			});
		} finally {
			retrying.delete(outcome.ruleId);
		}
	}

	/* ------------------------------------------------------- detail / player */

	async function openItem(item: SearchItem, outcome: RuleSearchOutcome) {
		savedScroll = scroller()?.scrollTop ?? 0;
		pushedDetail = true;
		played = null;
		detail = { item, ruleId: outcome.ruleId, ruleName: outcome.ruleName };
		appliedParams = '';
		await goto(
			panelUrl({ q: submitted, rule: outcome.ruleId, source: item.source, name: item.name }),
			{
				shallow: true
			}
		);
	}

	function closeDetail() {
		if (pushedDetail) {
			pushedDetail = false;
			history.back();
			return;
		}
		appliedParams = panelUrl({ q: submitted });
		void goto(panelUrl({ q: submitted }), { shallow: true, replace: true });
		detail = null;
		played = null;
		void restoreScroll();
	}

	function startPlayback(session: { roads: Road[]; roadIndex: number; episodeIndex: number }) {
		if (!detail) return;
		playback = {
			...session,
			ruleId: detail.ruleId,
			ruleName: resolvedRuleName || detail.ruleName,
			title: detail.item.name
		};
	}

	function stopPlayback() {
		playback = null;
	}

	function visibleItems(outcome: RuleSearchOutcome): SearchItem[] {
		return expanded.has(outcome.ruleId) ? outcome.items : outcome.items.slice(0, VISIBLE_HITS);
	}
</script>

<div bind:this={rootEl}>
	{#if !desktop}
		<EmptyState
			icon={DeviceMobile}
			title="请在桌面应用中使用"
			description="番剧规则要抓取站点页面，并在内嵌页面里嗅探真正的播放流。浏览器预览里没有这层能力，所以在桌面应用里再搜索吧。"
		/>
	{:else if animeRulesStore.loading && !animeRulesStore.loaded}
		<div class="flex flex-col gap-2.5" aria-busy="true" aria-label="正在载入番剧规则">
			<div class="skeleton h-[46px] w-full rounded-panel"></div>
			<div class="skeleton h-9 w-full max-w-lg rounded-full"></div>
		</div>
	{:else if animeRulesStore.rules.length === 0}
		{#if animeRulesStore.error}
			{@const failure = describeAnimeError(animeRulesStore.error)}
			<EmptyState icon={WarningCircle} title={failure.title} description={failure.detail}>
				{#snippet action()}
					<button
						type="button"
						onclick={() => void animeRulesStore.refresh()}
						class="press inline-flex h-9 items-center rounded-full border border-sep bg-fill/60 px-4 text-[12px] font-medium text-label hover:bg-fill-2"
					>
						重试
					</button>
				{/snippet}
			</EmptyState>
		{:else}
			<EmptyState
				icon={Storefront}
				title="番剧还需要一条规则"
				description="番剧不用豆瓣目录：每条 Kazumi 兼容规则都指向一个站点，由它决定去哪里搜索、怎么解析剧集和播放地址。先从规则库装一条，比如 AGE 或 moonci。"
			>
				{#snippet action()}
					<button
						type="button"
						onclick={() => (shopOpen = true)}
						class="press inline-flex h-9 items-center gap-1.5 rounded-full bg-accent px-4 text-[12.5px] font-semibold text-accent-label"
					>
						<Storefront size={13} weight="fill" aria-hidden="true" />
						打开规则库
					</button>
				{/snippet}
			</EmptyState>
		{/if}
	{:else}
		<!-- Installed rules: what is on, and the two ways to change it. -->
		<div
			class="mb-4 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-panel border border-sep/60 bg-elev/40 px-3.5 py-2.5"
		>
			<span class="text-caption font-semibold text-label-3">规则</span>
			<ul class="flex min-w-0 flex-wrap items-center gap-1.5">
				{#each animeRulesStore.enabled as entry (entry.id)}
					<li
						class="inline-flex h-6 max-w-[12rem] items-center gap-1.5 rounded-full bg-fill-2 px-2.5 text-[11.5px] text-label-2"
					>
						<span class="size-1.5 shrink-0 rounded-full bg-good" aria-hidden="true"></span>
						<span class="truncate">{entry.rule.name}</span>
					</li>
				{/each}
				{#if nothingEnabled}
					<li class="text-[11.5px] text-label-3">没有启用的规则</li>
				{:else if animeRulesStore.rules.length > animeRulesStore.enabled.length}
					<li class="text-[11px] text-label-3">
						+{animeRulesStore.rules.length - animeRulesStore.enabled.length} 已停用
					</li>
				{/if}
			</ul>
			<div class="ml-auto flex items-center gap-0.5">
				<button
					type="button"
					onclick={() => (shopOpen = true)}
					class="press tap inline-flex h-8 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
				>
					<Storefront size={13} aria-hidden="true" />
					规则库
				</button>
				<button
					type="button"
					onclick={() => (managerOpen = true)}
					class="press tap inline-flex h-8 items-center gap-1.5 rounded-full px-2.5 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
				>
					<SlidersHorizontal size={13} aria-hidden="true" />
					管理
				</button>
			</div>
		</div>

		{#if detail}
			{#key `${detail.ruleId}|${detail.item.source}`}
				<AnimeDetail
					ruleId={detail.ruleId}
					ruleName={resolvedRuleName}
					item={detail.item}
					{played}
					onback={closeDetail}
					onplay={startPlayback}
				/>
			{/key}
		{:else}
			<SearchField
				class="mb-5 w-full max-w-lg"
				size="md"
				bind:value={keyword}
				placeholder="番剧名，比如 葬送的芙莉莲"
				onsubmit={(term) => void runSearch(term)}
			/>

			{#if searching}
				<div
					class="grid gap-3 md:grid-cols-2 2xl:grid-cols-3"
					aria-busy="true"
					aria-label="正在搜索番剧"
				>
					{#each animeRulesStore.enabled as entry (entry.id)}
						<section class="overflow-hidden rounded-panel border border-sep/60 bg-elev/40">
							<header class="flex items-center gap-2 border-b border-sep/60 px-4 py-2.5">
								<Spinner class="size-3.5 shrink-0 text-label-3" label="正在搜索" />
								<h3 class="min-w-0 truncate text-[12.5px] font-semibold text-label-2">
									{entry.rule.name}
								</h3>
							</header>
							<div class="space-y-3 px-4 py-3.5">
								<div class="skeleton h-3 w-2/3 rounded-full"></div>
								<div class="skeleton h-3 w-1/2 rounded-full"></div>
								<div class="skeleton h-3 w-3/5 rounded-full"></div>
							</div>
						</section>
					{/each}
				</div>
			{:else if searchError}
				<EmptyState
					icon={WarningCircle}
					title={searchFailure.title}
					description={searchFailure.detail}
				>
					{#snippet action()}
						<button
							type="button"
							onclick={() => void runSearch(submitted || keyword)}
							class="press inline-flex h-9 items-center rounded-full border border-sep bg-fill/60 px-4 text-[12px] font-medium text-label hover:bg-fill-2"
						>
							重试
						</button>
					{/snippet}
				</EmptyState>
			{:else if nothingEnabled}
				<EmptyState
					icon={SlidersHorizontal}
					title="没有启用的规则"
					description="规则都停用了，搜索不会向任何站点发出请求。在规则管理里打开至少一条。"
				>
					{#snippet action()}
						<button
							type="button"
							onclick={() => (managerOpen = true)}
							class="press inline-flex h-9 items-center rounded-full border border-sep bg-fill/60 px-4 text-[12px] font-medium text-label hover:bg-fill-2"
						>
							管理规则
						</button>
					{/snippet}
				</EmptyState>
			{:else if submitted === ''}
				<EmptyState
					icon={MagnifyingGlass}
					title="搜一部番剧"
					description={`输入番剧名，${animeRulesStore.enabled.length} 条启用的规则会各自去站点上查找；点开结果就能选集播放。`}
				/>
			{:else if searchReady && totalItems === 0}
				<EmptyState
					icon={MagnifyingGlass}
					title={`没有找到「${submitted}」`}
					description="换个更短的名字，或者在规则库里多装一条规则——不同站点收的番剧不一样。"
				>
					{#snippet action()}
						<button
							type="button"
							onclick={() => (shopOpen = true)}
							class="press inline-flex h-9 items-center gap-1.5 rounded-full border border-sep bg-fill/60 px-4 text-[12px] font-medium text-label hover:bg-fill-2"
						>
							<Storefront size={13} aria-hidden="true" />
							打开规则库
						</button>
					{/snippet}
				</EmptyState>
			{:else if searchReady}
				<div class="mb-3 flex flex-wrap items-baseline gap-x-1.5 text-[11px] text-label-3">
					<span>
						<span class="font-medium text-label">{totalItems}</span> 个结果
					</span>
					<span aria-hidden="true">·</span>
					<span>
						<span class="font-medium text-label">{hitRules}</span>/{outcomes.length} 条规则命中
					</span>
					{#if failedRules > 0}
						<span aria-hidden="true">·</span>
						<span class="text-bad">{failedRules} 条规则失败</span>
					{/if}
					{#if slowest > 0}
						<span aria-hidden="true">·</span>
						<span>用「{submitted}」查了 {formatElapsed(slowest)}</span>
					{/if}
				</div>

				<div class="grid items-start gap-3 md:grid-cols-2 2xl:grid-cols-3">
					{#each outcomes as outcome (outcome.ruleId)}
						{@const failure = outcome.error ? describeAnimeError(outcome.error) : null}
						<section
							class="flex min-w-0 flex-col overflow-hidden rounded-panel border border-sep/60 bg-elev/40"
							aria-labelledby={`anime-rule-${outcome.ruleId}`}
						>
							<header class="flex min-h-10 items-center gap-2 border-b border-sep/60 px-4 py-2">
								{#if retrying.has(outcome.ruleId)}
									<Spinner class="size-3.5 shrink-0 text-label-3" label="正在重试" />
								{:else}
									<span
										class="size-1.5 shrink-0 rounded-full"
										class:bg-good={outcome.items.length > 0}
										class:bg-label-4={outcome.items.length === 0}
										aria-hidden="true"
									></span>
								{/if}
								<h3
									id={`anime-rule-${outcome.ruleId}`}
									class="min-w-0 truncate text-[12.5px] font-semibold text-label"
								>
									{outcome.ruleName}
								</h3>
								{#if outcome.error}
									<span class="tnum shrink-0 text-[10px] text-label-3">失败</span>
								{:else}
									<span class="tnum shrink-0 text-[10px] text-label-3">
										{outcome.items.length} 个
									</span>
								{/if}
								{#if outcome.elapsedMs > 0}
									<span class="tnum ml-auto shrink-0 text-[10px] text-label-3">
										{formatElapsed(outcome.elapsedMs)}
									</span>
								{/if}
							</header>

							{#if failure}
								<div class="px-4 py-3">
									<p class="text-[12px] font-medium text-label">{failure.title}</p>
									<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">
										{failure.detail}
									</p>
									<button
										type="button"
										onclick={() => void retryRule(outcome)}
										disabled={retrying.has(outcome.ruleId)}
										class="press mt-2 inline-flex h-8 items-center rounded-full border border-sep bg-fill/60 px-3 text-[11.5px] font-medium text-label hover:bg-fill-2 disabled:opacity-40"
									>
										只重试这条规则
									</button>
								</div>
							{:else if outcome.items.length === 0}
								<p class="px-4 py-3 text-[11.5px] leading-relaxed text-label-3">
									这条规则没有匹配到「{submitted}」。
								</p>
							{:else}
								<ul class="min-w-0 flex-1 divide-y divide-sep/50">
									{#each visibleItems(outcome) as item (item.source)}
										<li>
											<button
												type="button"
												onclick={() => void openItem(item, outcome)}
												class="group flex min-h-11 w-full min-w-0 items-center gap-2 px-4 py-2.5 text-left transition-colors hover:bg-fill focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
											>
												<span class="min-w-0 flex-1 truncate text-[12.5px] text-label">
													{item.name}
												</span>
												<CaretRight
													size={11}
													weight="bold"
													class="shrink-0 text-label-3 transition-transform duration-(--dur-2) ease-(--ease-standard) group-hover:translate-x-0.5"
													aria-hidden="true"
												/>
											</button>
										</li>
									{/each}
								</ul>
								{#if outcome.items.length > VISIBLE_HITS}
									<button
										type="button"
										onclick={() =>
											expanded.has(outcome.ruleId)
												? expanded.delete(outcome.ruleId)
												: expanded.add(outcome.ruleId)}
										class="press min-h-9 border-t border-sep/50 px-4 py-2 text-left text-[11px] font-medium text-label-3 transition-colors hover:bg-fill hover:text-label"
									>
										{expanded.has(outcome.ruleId)
											? '收起'
											: `展开其余 ${outcome.items.length - VISIBLE_HITS} 个`}
									</button>
								{/if}
							{/if}
						</section>
					{/each}
				</div>
			{/if}
		{/if}
	{/if}
</div>

<RuleShopDialog bind:open={shopOpen} />
<RuleManagerDialog bind:open={managerOpen} {keyword} onshop={() => (shopOpen = true)} />

{#if playback}
	<AnimePlayer
		ruleId={playback.ruleId}
		ruleName={playback.ruleName}
		title={playback.title}
		roads={playback.roads}
		roadIndex={playback.roadIndex}
		episodeIndex={playback.episodeIndex}
		onclose={stopPlayback}
		onprogress={(road, episode) => (played = { road, episode })}
	/>
{/if}
