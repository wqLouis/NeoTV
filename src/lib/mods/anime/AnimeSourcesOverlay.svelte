<script module lang="ts">
	import type { BangumiSubject } from '#lib/api/bangumi';

	/** The last episode opened from this panel, so reopening marks it. */
	export interface AnimePlayed {
		subjectId: number;
		ruleId: string;
		source: string;
		road: number;
		episode: number;
		/** Set by 片库's resume: the episode's own page URL, which is what still
		 *  identifies it after a site reorders its chapter list. */
		episodeUrl?: string;
	}

	/** What the panel needs to open: a full Bangumi subject from a grid, or only
	 *  the id/title/cover a stored favourite keeps. The detail call fills the
	 *  rest when they are missing. */
	export type AnimeSubjectSeed = Pick<BangumiSubject, 'id' | 'title'> & Partial<BangumiSubject>;
</script>

<script lang="ts">
	/**
	 * 番剧 source panel.
	 *
	 * Bangumi supplies the subject — title, score, tags, summary — and every
	 * enabled Kazumi-compatible rule is asked for the subject's Chinese title.
	 * A rule hit is a page on that rule's site; its chapters are the roads and
	 * episodes; an episode hands off to `AnimePlayer`.
	 *
	 * Same shell grammar as `VideoSourceOverlay`: a modal `<dialog>` on a
	 * desktop, a full-height sheet below `lg`, poster pane left / list pane
	 * right. A failing rule is reported inside its own card and never costs the
	 * other rules their results.
	 */
	import { untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import {
		CaretLeft,
		CaretRight,
		DeviceMobile,
		Heart,
		MagnifyingGlass,
		Play,
		SlidersHorizontal,
		WarningCircle,
		X
	} from 'phosphor-svelte';
	import { toast } from 'svelte-sonner';
	import CachedImage from '#lib/components/CachedImage.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import { scrollEdge } from '#lib/actions/scroll-edge';
	import { favouritesStore } from '#lib/stores/favourites.svelte';
	import { enableLightDismissFallback, hideDialog, showDialog } from '#lib/utils/dialog';
	import { getSubject } from '#lib/api/bangumi';
	import { animeApi, describeAnimeError, isDesktop, toAnimeError } from './api';
	import { MORPH, morph } from '#lib/utils/morph';
	import { animeRulesStore } from './rules.svelte';
	import { episodeLabel, formatElapsed, hostOf } from './format';
	import AnimePlayer from './AnimePlayer.svelte';
	import type { AnimeError, Road, RuleSearchOutcome, SearchItem } from './types';

	/** How many hits one rule shows before it folds the rest. */
	const VISIBLE_HITS = 5;

	let {
		subject: seed = null,
		open = $bindable(false),
		played = $bindable(null)
	}: {
		subject?: AnimeSubjectSeed | null;
		open?: boolean;
		played?: AnimePlayed | null;
	} = $props();

	/** A grid already hands over a full subject; a stored favourite carries only
	 *  id/title/cover, so the empty fields stay empty until the detail lands. */
	function toSubject(value: AnimeSubjectSeed): BangumiSubject {
		return {
			id: value.id,
			title: value.title,
			original: value.original ?? '',
			cover: value.cover ?? '',
			score: value.score ?? 0,
			rank: value.rank ?? 0,
			ratingTotal: value.ratingTotal ?? 0,
			airDate: value.airDate ?? '',
			airWeekday: value.airWeekday ?? 0,
			eps: value.eps ?? 0,
			platform: value.platform ?? '',
			tags: value.tags ?? [],
			summary: value.summary ?? '',
			info: value.info ?? ''
		};
	}

	/* Everything below reads `subject` as a complete record; only the seed is
	   allowed to be partial. */
	const subject = $derived(seed ? toSubject(seed) : null);

	const desktop = isDesktop();

	let dialogEl = $state<HTMLDialogElement | null>(null);
	/* The detail endpoint fills the synopsis a trending entry does not carry. */
	let detail = $state<BangumiSubject | null>(null);
	let detailFade = $state({ start: false, end: false });
	/* The compact sheet scrolls as one page, so view changes re-anchor it. */
	let sheetBody = $state<HTMLDivElement | null>(null);
	let sourcePaneEl = $state<HTMLDivElement | null>(null);
	let sourceFade = $state({ start: false, end: false });
	let summaryOpen = $state(false);

	let outcomes = $state<RuleSearchOutcome[]>([]);
	let searching = $state(false);
	let searchError = $state<AnimeError | null>(null);
	/* `none` = no enabled rule, `error` = the installed list could not be read. */
	let rulesProblem = $state<'none' | 'error' | null>(null);
	let requested = $state(0);
	let token = 0;
	let openedFor = '';

	/* One rule hit, opened into its chapter list. */
	let picked = $state<{ ruleId: string; ruleName: string; item: SearchItem } | null>(null);
	let roads = $state<Road[]>([]);
	let roadIndex = $state(0);
	let roadsLoading = $state(false);
	let roadError = $state<AnimeError | null>(null);
	let roadToken = 0;

	const expanded = new SvelteSet<string>();
	const retrying = new SvelteSet<string>();

	let playback = $state<{
		roads: Road[];
		roadIndex: number;
		episodeIndex: number;
		ruleId: string;
		ruleName: string;
		title: string;
		subjectId: number;
		subjectTitle: string;
		subjectCover: string;
	} | null>(null);

	/* What the pane shows: the card's own metadata, enriched by the detail call. */
	const info = $derived(detail ?? subject);

	const summary = $derived.by(() => {
		const text = info?.summary ?? '';
		if (!text) return '';
		/* Bangumi appends the original-language synopsis behind this marker. */
		return (text.split('[简介原文]')[0] ?? text).replace(/\r\n/g, '\n').trim();
	});

	const totalItems = $derived(outcomes.reduce((sum, outcome) => sum + outcome.items.length, 0));
	const hitRules = $derived(outcomes.filter((outcome) => outcome.items.length > 0).length);
	const failedRules = $derived(outcomes.filter((outcome) => outcome.error).length);
	const rulesLoading = $derived(animeRulesStore.loading && !animeRulesStore.loaded);
	const searchFailure = $derived(describeAnimeError(searchError));
	const roadFailure = $derived(describeAnimeError(roadError));

	const road = $derived(roads[roadIndex] ?? roads[0] ?? null);
	const episodes = $derived(
		road ? road.urls.map((_, index) => episodeLabel(road.identifiers, index)) : []
	);

	/* The raw info line repeats the meta; only its credits are new. */
	const staffLine = $derived.by(() => {
		const raw = info?.info ?? '';
		if (!raw) return '';
		const parts = raw
			.split('/')
			.map((part) => part.replace(/[（(][^）)]*[）)]/g, '').trim())
			.filter(Boolean)
			.filter(
				(part) =>
					!/^\d{1,4}\s*[话集]/.test(part) && !/^\d{4}年/.test(part) && part !== info?.platform
			);
		return parts.slice(0, 4).join(' · ');
	});

	const metaLine = $derived(
		[
			info?.platform ?? '',
			info && info.eps > 0 ? `${info.eps} 话` : '',
			info?.airDate ? `首播 ${info.airDate}` : ''
		]
			.filter(Boolean)
			.join(' · ')
	);

	const statusLine = $derived.by(() => {
		if (!desktop) return '浏览器预览只能查看番剧资料';
		if (rulesLoading) return '正在读取番剧规则…';
		if (rulesProblem === 'error') return '番剧规则读取失败';
		if (rulesProblem === 'none') return '还没有启用的番剧规则';
		if (searching) return `正在 ${requested} 条规则上搜索「${subject?.title ?? ''}」…`;
		if (searchError) return '番剧搜索没有完成';
		if (outcomes.length > 0) return `${totalItems} 个结果 · ${hitRules} 条规则命中`;
		return '番剧片源';
	});

	/** The last-played episode, only when it belongs to what is open now. */
	const pickedPlayed = $derived(
		played &&
			picked &&
			subject &&
			played.subjectId === subject.id &&
			played.ruleId === picked.ruleId
			? played
			: null
	);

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

	/*
	 * One search per opening. The key is the subject id, so re-rendering the
	 * panel (a resize, a rule list update) never fires a second search.
	 */
	$effect(() => {
		const isOpen = open;
		const current = subject;
		if (!isOpen || !current) {
			openedFor = '';
			return;
		}
		untrack(() => {
			const key = `${current.id}`;
			if (openedFor === key) return;
			openedFor = key;
			detail = null;
			void begin(current);
			/* The grid carries tags and platform but no synopsis; a stored
			   favourite carries neither. Only a subject that is actually
			   missing something asks, so a complete one is never fetched twice. */
			if (!current.summary || !current.platform || current.tags.length === 0) {
				void loadDetail(current);
			}
		});
	});

	$effect(() => () => {
		/* A closing panel must not write to a player that is already gone. */
		token += 1;
		roadToken += 1;
	});

	/*
	 * Below `md` the poster and the list are one scrolling sheet, so opening a
	 * rule's chapters at the bottom of that page would leave the reader at the
	 * poster. Re-anchor on each view change; a mouse never needs it.
	 */
	$effect(() => {
		const chapters = picked !== null;
		/* Tracked so the view re-anchors once the episode grid has arrived. */
		const loadingChapters = roadsLoading;
		const body = sheetBody;
		const pane = sourcePaneEl;
		if (!body || !pane) return;
		if (!matchMedia('(max-width: 767.98px)').matches) return;
		/* An opening sheet stays at the poster until the reader moves. */
		if (!chapters && !loadingChapters && body.scrollTop === 0) return;
		untrack(() => {
			const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
			pane.scrollIntoView({
				block: chapters || loadingChapters ? 'start' : 'nearest',
				behavior: reduce ? 'auto' : 'smooth'
			});
		});
	});

	/** Sandboxed detail metadata; a failure leaves the card's own fields in place. */
	async function loadDetail(current: BangumiSubject) {
		try {
			const full = await getSubject(current.id);
			if (open && subject?.id === current.id) detail = full;
		} catch (error) {
			console.warn('[AnimeSources] Detail unavailable:', error);
		}
	}

	/** Reset, then search every enabled rule once. */
	async function begin(current: BangumiSubject) {
		const request = ++token;
		outcomes = [];
		searchError = null;
		rulesProblem = null;
		searching = false;
		picked = null;
		roads = [];
		roadIndex = 0;
		roadsLoading = false;
		roadError = null;
		summaryOpen = false;
		expanded.clear();
		roadToken += 1;
		/* A sheet that is reopening starts at the poster, not mid-page. */
		if (sheetBody) sheetBody.scrollTop = 0;

		/* Non-desktop: the metadata is still worth showing; nothing is fetched. */
		if (!desktop) return;

		if (!animeRulesStore.loaded) {
			await animeRulesStore.refresh();
			if (request !== token) return;
		}
		if (!animeRulesStore.loaded) {
			rulesProblem = 'error';
			return;
		}

		const ids = animeRulesStore.enabledIds;
		requested = ids.length;
		if (ids.length === 0) {
			rulesProblem = 'none';
			return;
		}

		searching = true;
		try {
			const result = await animeApi.search(current.title, ids);
			if (request !== token) return;
			/* Usable rules first: a failing rule never pushes results down. */
			outcomes = [...result].sort((a, b) => {
				const rank = (outcome: RuleSearchOutcome) =>
					outcome.error ? 2 : outcome.items.length === 0 ? 1 : 0;
				return rank(a) - rank(b) || a.ruleName.localeCompare(b.ruleName, 'zh-Hans-CN');
			});
			/* A row opened from 片库 asks for one rule's hit and the episode it
			   stopped on. */
			await resumeFromHint(current);
		} catch (cause) {
			if (request !== token) return;
			searchError = toAnimeError(cause);
		} finally {
			if (request === token) searching = false;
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
		if (retrying.has(outcome.ruleId) || !subject) return;
		retrying.add(outcome.ruleId);
		const started = performance.now();
		try {
			const items = await animeApi.ruleSearch(outcome.ruleId, subject.title);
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

	function visibleItems(outcome: RuleSearchOutcome): SearchItem[] {
		return expanded.has(outcome.ruleId) ? outcome.items : outcome.items.slice(0, VISIBLE_HITS);
	}

	function toggleExpanded(ruleId: string) {
		if (expanded.has(ruleId)) expanded.delete(ruleId);
		else expanded.add(ruleId);
	}

	function chooseHit(outcome: RuleSearchOutcome, item: SearchItem) {
		picked = { ruleId: outcome.ruleId, ruleName: outcome.ruleName, item };
		void loadChapters();
	}

	/**
	 * 片库 stores the rule and the episode URL, not a search hit: reopen that
	 * rule's first hit and let `loadChapters` land on the road holding the URL.
	 * A record predating those fields arrives without a hint, and the panel
	 * stays on the plain result list.
	 */
	async function resumeFromHint(current: BangumiSubject) {
		const hint = played;
		if (!hint?.episodeUrl || hint.subjectId !== current.id) return;
		const outcome = outcomes.find((entry) => entry.ruleId === hint.ruleId);
		const item = outcome?.items[0];
		if (!outcome || !item) return;
		picked = { ruleId: outcome.ruleId, ruleName: outcome.ruleName, item };
		await loadChapters();
	}

	function backToResults() {
		roadToken += 1;
		picked = null;
		roads = [];
		roadIndex = 0;
		roadsLoading = false;
		roadError = null;
	}

	async function loadChapters() {
		const current = picked;
		if (!current) return;
		const request = ++roadToken;
		roadsLoading = true;
		roadError = null;
		roads = [];
		roadIndex = 0;
		try {
			const result = await animeApi.chapters(current.ruleId, current.item.source);
			if (request !== roadToken) return;
			roads = result;
			/*
			 * A 片库 resume names an episode URL, not a road: find the road that
			 * still holds it and re-point the marker at the episode's real index.
			 * Otherwise reopen on the road that was last played, when it exists.
			 */
			const hint = played;
			const hintUrl = hint?.episodeUrl ?? '';
			const hintedRoad =
				hint && hintUrl && hint.ruleId === current.ruleId
					? result.findIndex((entry) => entry.urls.includes(hintUrl))
					: -1;
			const hintedTarget = hintedRoad >= 0 ? result[hintedRoad] : undefined;
			if (hint && hintedTarget) {
				const hintedEpisode = hintedTarget.urls.indexOf(hintUrl);
				roadIndex = hintedRoad;
				played = {
					...hint,
					road: hintedRoad,
					episode: hintedEpisode >= 0 ? hintedEpisode : hint.episode
				};
			} else {
				const mark = pickedPlayed;
				roadIndex = mark && mark.road < result.length ? mark.road : 0;
			}
		} catch (cause) {
			if (request !== roadToken) return;
			roadError = toAnimeError(cause);
		} finally {
			if (request === roadToken) roadsLoading = false;
		}
	}

	/*
	 * The panel becomes the film: the sheet is the surface the player grows out
	 * of, so the two are one element across the cut instead of a dialog closing
	 * and a black screen appearing.
	 */
	function play(index: number) {
		const current = picked;
		const currentRoad = road;
		if (!current || !currentRoad || !subject) return;
		const roadPosition = roads.indexOf(currentRoad);
		played = {
			subjectId: subject.id,
			ruleId: current.ruleId,
			source: current.item.source,
			road: roadPosition,
			episode: index
		};
		const request = {
			roads,
			roadIndex: roadPosition,
			episodeIndex: index,
			ruleId: current.ruleId,
			ruleName: current.ruleName,
			title: current.item.name,
			subjectId: subject.id,
			subjectTitle: subject.title,
			subjectCover: subject.cover
		};
		void morph(() => {
			open = false;
			playback = request;
		});
	}

	/* Leaving the player returns to the source panel it came from, not to the
	   grid: the episode that failed is still on screen, one road away. The
	   curtain shrinks back into that panel, the same move played backwards. */
	function stopPlayback() {
		void morph(() => {
			playback = null;
			open = true;
		});
	}

	function openSettings() {
		open = false;
		void goto(resolve('/settings'));
	}

	/* The same entry the 豆瓣 panel writes, under its own source key: a Bangumi
	   subject and a Douban subject can share an id without being the same show. */
	const favourited = $derived(subject ? favouritesStore.has(String(subject.id), 'bangumi') : false);

	function toggleFavourite() {
		const current = info;
		if (!current) return;
		const id = String(current.id);
		if (favouritesStore.has(id, 'bangumi')) {
			favouritesStore.remove(id, 'bangumi');
			toast.success('已取消收藏');
			return;
		}
		favouritesStore.add({
			id,
			title: current.title,
			cover: current.cover,
			source: 'bangumi'
		});
		toast.success('已添加到收藏');
	}

	function close() {
		open = false;
	}
</script>

<dialog
	bind:this={dialogEl}
	data-sheet
	closedby="any"
	aria-label={subject ? `${subject.title} 番剧片源` : '番剧片源'}
	onclose={close}
	class="m-auto max-h-[min(50rem,calc(var(--app-h)-1.5rem))] w-[calc(100%-1.5rem)] max-w-[min(56rem,calc(var(--app-w)-3rem))] max-lg:m-0 max-lg:h-[var(--app-h)] max-lg:max-h-none max-lg:w-[var(--app-w)] max-lg:max-w-none"
>
	{#if subject}
		<div
			class="flex h-[min(50rem,calc(var(--app-h)-1.5rem))] flex-col overflow-hidden rounded-[18px] border border-sep/80 bg-elev text-label shadow-float max-lg:h-full max-lg:max-h-none max-lg:rounded-none max-lg:border-0"
			style:view-transition-name={playback ? '' : MORPH.surface}
		>
			<header
				class="flex items-center gap-3 border-b border-sep/60 px-5 py-3 max-lg:pt-[max(0.75rem,var(--safe-top))]"
			>
				<div class="min-w-0 flex-1">
					<p class="truncate text-caption text-label-2">{statusLine}</p>
				</div>
				<button
					type="button"
					aria-pressed={favourited}
					aria-label={favourited ? '取消收藏' : '添加到收藏'}
					onclick={toggleFavourite}
					class="tap press grid size-8 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:text-label pointer-coarse:size-11"
				>
					<Heart
						size={15}
						weight={favourited ? 'fill' : 'regular'}
						class={favourited ? 'text-accent' : ''}
						aria-hidden="true"
					/>
				</button>
				<button
					type="button"
					aria-label="关闭"
					onclick={() => dialogEl && hideDialog(dialogEl)}
					class="tap press grid size-8 place-items-center rounded-full bg-fill text-label-2 transition-colors hover:text-label pointer-coarse:size-11"
				>
					<X size={15} class="pointer-coarse:size-[17px]" aria-hidden="true" />
				</button>
			</header>

			<div
				bind:this={sheetBody}
				class="scrollbar-hide flex min-h-0 flex-1 flex-col max-md:block max-md:overflow-y-auto max-md:overscroll-contain md:flex-row"
			>
				<!-- The subject pane: the poster is the card, the copy sits on its fade. -->
				<div
					class="relative min-w-0 shrink-0 border-sep/60 md:w-[17rem] md:border-r lg:w-[19rem] {picked
						? 'max-md:hidden'
						: ''}"
				>
					<div
						class="custom-scroll h-full min-h-0 overflow-y-auto overscroll-contain max-md:h-auto max-md:overflow-visible"
						use:scrollEdge={{ onchange: (state) => (detailFade = state) }}
					>
						<div class="relative">
							<div
								class="aspect-2/3 max-h-[46vh] w-full overflow-hidden bg-fill-2 md:max-h-none"
								style:view-transition-name={playback ? '' : MORPH.poster}
							>
								<CachedImage
									src={info?.cover ?? subject.cover}
									alt={info?.title ?? subject.title}
									class="size-full object-cover"
									lazy={false}
								/>
							</div>
							<span class="poster-scrim" aria-hidden="true"></span>
							<span class="poster-blur" aria-hidden="true"></span>

							<div class="absolute inset-x-0 bottom-0 z-1 px-5 pb-4">
								{#if (info?.score ?? 0) > 0}
									<p class="text-caption font-semibold text-white/75">
										Bangumi <span class="tnum text-white">{info?.score.toFixed(1)}</span>
									</p>
								{/if}
								<h2
									class="mt-1 text-[1.5rem] leading-[1.1] font-bold tracking-[-0.02em] text-balance text-white"
									style:view-transition-name={playback ? '' : MORPH.title}
								>
									{info?.title ?? subject.title}
								</h2>
								{#if info?.original && info.original !== info.title}
									<p class="mt-1 truncate text-caption text-white/60">{info.original}</p>
								{/if}
								{#if metaLine}
									<p class="mt-1.5 text-caption leading-snug text-white/75">{metaLine}</p>
								{/if}
							</div>
						</div>

						<div class="px-5 py-5">
							{#if info && info.tags.length > 0}
								<ul class="flex flex-wrap gap-1" aria-label="标签">
									{#each info.tags as tag (tag)}
										<li class="rounded-full bg-fill px-2 py-0.5 text-[10.5px] text-label-2">
											{tag}
										</li>
									{/each}
								</ul>
							{/if}

							{#if summary}
								<section class="mt-4">
									<h3 class="mb-1.5 text-caption font-medium text-label-3">简介</h3>
									<p
										class="text-caption leading-relaxed whitespace-pre-line text-label-2 {summaryOpen
											? ''
											: 'line-clamp-6'}"
									>
										{summary}
									</p>
									{#if !summaryOpen && summary.length > 140}
										<button
											type="button"
											onclick={() => (summaryOpen = true)}
											class="press mt-1 text-caption font-medium text-accent-text pointer-coarse:inline-flex pointer-coarse:h-11 pointer-coarse:items-center"
										>
											展开
										</button>
									{/if}
								</section>
							{/if}

							{#if staffLine}
								<section class="mt-4">
									<h3 class="mb-1.5 text-caption font-medium text-label-3">主创</h3>
									<p class="text-caption leading-relaxed text-label-2">{staffLine}</p>
								</section>
							{/if}
						</div>
					</div>

					<div
						class="edge-fade edge-fade-t top-0"
						style="--edge-color: var(--bg-elev)"
						data-visible={detailFade.start}
						aria-hidden="true"
					></div>
					<div
						class="edge-fade edge-fade-b bottom-0"
						style="--edge-color: var(--bg-elev)"
						data-visible={detailFade.end}
						aria-hidden="true"
					></div>
				</div>

				<!-- The source pane: rule results, then one rule's chapters. -->
				<div
					bind:this={sourcePaneEl}
					class="relative flex min-h-0 min-w-0 flex-1 flex-col max-md:block max-md:flex-none"
				>
					{#if picked}
						<div class="flex items-center gap-1.5 px-3 pt-3">
							<button
								type="button"
								onclick={backToResults}
								class="press inline-flex h-8 items-center gap-1 rounded-full px-2 text-[11.5px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label pointer-coarse:h-11 pointer-coarse:px-3"
							>
								<CaretLeft size={11} weight="bold" aria-hidden="true" />
								返回片源
							</button>
							<span class="ml-auto truncate text-[10px] text-label-3">
								{hostOf(picked.item.source)}
							</span>
						</div>
						<div class="px-5 pt-1">
							<p class="truncate text-caption text-label-3">{picked.ruleName} 规则</p>
							<h3 class="mt-0.5 truncate text-title-3 text-label">{picked.item.name}</h3>
							{#if road && !roadsLoading}
								<p class="mt-0.5 text-[11px] text-label-3">
									{road.name} · {episodes.length} 集
								</p>
							{/if}
						</div>
					{:else}
						<div class="flex items-center justify-between gap-3 px-5 pt-4 pb-2">
							<h3 class="text-footnote font-semibold text-label-2">片源</h3>
							<span class="truncate text-caption text-label-3">
								{#if searching}
									正在搜索…
								{:else if outcomes.length > 0}
									{failedRules > 0 ? `${failedRules} 条规则失败` : `${hitRules} 条规则命中`}
								{/if}
							</span>
						</div>
					{/if}

					<div class="relative min-h-0 min-w-0 flex-1 max-md:min-h-0">
						<div
							class="custom-scroll h-full min-h-0 overflow-y-auto overscroll-contain px-3 pb-[max(1rem,var(--safe-bottom))] max-md:h-auto max-md:overflow-visible"
							use:scrollEdge={{ onchange: (state) => (sourceFade = state) }}
						>
							{#if picked}
								<!-- Chapters -->
								{#if roadsLoading}
									<div class="px-2 pt-3" aria-busy="true" aria-label="正在读取剧集">
										<div class="skeleton h-3 w-24 rounded-full"></div>
										<div class="mt-3 grid grid-cols-4 gap-1.5 sm:grid-cols-5 lg:grid-cols-6">
											{#each Array.from({ length: 18 }, (_, index) => `e${index}`) as key (key)}
												<div class="skeleton h-9 rounded-[10px] pointer-coarse:h-11"></div>
											{/each}
										</div>
									</div>
								{:else if roadError}
									<div
										class="mx-2 mt-3 flex items-start gap-2.5 rounded-[12px] bg-fill/50 px-3.5 py-3"
									>
										<WarningCircle size={15} class="mt-0.5 shrink-0 text-bad" aria-hidden="true" />
										<div class="min-w-0 flex-1">
											<p class="text-[12.5px] font-medium text-label">{roadFailure.title}</p>
											<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">
												{roadFailure.detail}
											</p>
											<div class="mt-2 flex flex-wrap items-center gap-1.5">
												<button
													type="button"
													onclick={() => void loadChapters()}
													class="press inline-flex h-8 items-center rounded-full border border-sep bg-fill/60 px-3 text-[11.5px] font-medium text-label transition-colors hover:bg-fill-2 pointer-coarse:h-11"
												>
													重试
												</button>
												<button
													type="button"
													onclick={backToResults}
													class="press inline-flex h-8 items-center rounded-full px-2.5 text-[11.5px] font-medium text-label-3 transition-colors hover:text-label pointer-coarse:h-11"
												>
													换一条
												</button>
											</div>
										</div>
									</div>
								{:else if roads.length === 0}
									<div class="mx-2 mt-3 rounded-[12px] bg-fill/50 px-3.5 py-3">
										<p class="text-[12.5px] font-medium text-label">这条结果没有剧集</p>
										<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">
											规则解析不到播放线路，可能页面结构变了，也可能这个条目只有介绍页。
										</p>
										<div class="mt-2 flex flex-wrap items-center gap-1.5">
											<button
												type="button"
												onclick={() => void loadChapters()}
												class="press inline-flex h-8 items-center rounded-full border border-sep bg-fill/60 px-3 text-[11.5px] font-medium text-label transition-colors hover:bg-fill-2 pointer-coarse:h-11"
											>
												重试
											</button>
											<button
												type="button"
												onclick={backToResults}
												class="press inline-flex h-8 items-center rounded-full px-2.5 text-[11.5px] font-medium text-label-3 transition-colors hover:text-label pointer-coarse:h-11"
											>
												换一条
											</button>
										</div>
									</div>
								{:else if road}
									{#if roads.length > 1}
										<section class="px-2 pt-3" aria-labelledby="anime-overlay-roads">
											<h4
												id="anime-overlay-roads"
												class="mb-2 text-caption font-semibold text-label-3"
											>
												线路
											</h4>
											<div class="flex flex-wrap gap-1.5">
												{#each roads as entry, index (entry.name + index)}
													<button
														type="button"
														aria-pressed={index === roadIndex}
														onclick={() => (roadIndex = index)}
														class="press inline-flex h-9 max-w-full min-w-0 items-center gap-1.5 rounded-full border px-3 text-[12px] font-medium transition-colors pointer-coarse:h-11 {index ===
														roadIndex
															? 'border-transparent bg-label text-bg'
															: 'border-sep bg-fill/60 text-label-2 hover:bg-fill hover:text-label'}"
													>
														<span class="truncate">{entry.name}</span>
														<span
															class="tnum shrink-0 text-[10px] {index === roadIndex
																? 'text-bg/60'
																: 'text-label-3'}"
														>
															{entry.urls.length} 集
														</span>
													</button>
												{/each}
											</div>
										</section>
									{/if}

									<section class="px-2 pt-3" aria-labelledby="anime-overlay-episodes">
										<div class="mb-2 flex items-baseline justify-between gap-3">
											<h4
												id="anime-overlay-episodes"
												class="text-caption font-semibold text-label-3"
											>
												{roads.length > 1 ? '选集' : road.name}
											</h4>
											<p class="tnum text-[10.5px] text-label-3">{episodes.length} 集</p>
										</div>
										{#if episodes.length === 0}
											<p class="rounded-[10px] bg-fill/50 px-3.5 py-3 text-[11.5px] text-label-3">
												这条线路是空的。
											</p>
										{:else}
											<div class="grid grid-cols-4 gap-1.5 sm:grid-cols-5 lg:grid-cols-6">
												{#each episodes as name, index (index)}
													{@const current =
														Boolean(pickedPlayed) &&
														pickedPlayed?.road === roadIndex &&
														pickedPlayed?.episode === index}
													<button
														type="button"
														onclick={() => play(index)}
														title={name}
														aria-label={`播放 ${name}`}
														class="press flex h-9 min-w-0 items-center justify-center gap-1 rounded-[10px] border px-1.5 text-[11.5px] font-medium transition-colors pointer-coarse:h-11 {current
															? 'border-transparent bg-accent-soft text-accent-text'
															: 'border-sep/70 bg-fill/40 text-label-2 hover:border-sep hover:bg-fill hover:text-label'}"
													>
														{#if current}
															<Play size={9} weight="fill" class="shrink-0" aria-hidden="true" />
														{/if}
														<span class="truncate">{name}</span>
													</button>
												{/each}
											</div>
										{/if}
									</section>

									<p class="mt-4 px-2 text-[10.5px] leading-relaxed text-label-3">
										选一集后会在播放器里解析这条线路的播放地址，站点需要嗅探时最多等约 25 秒。
									</p>
								{/if}
							{:else if !desktop}
								<EmptyState
									icon={DeviceMobile}
									title="请在桌面应用中使用"
									description="番剧搜索要在桌面端的规则引擎里抓取站点，并在内嵌页面里嗅探播放流。浏览器预览里只能查看 Bangumi 的片目资料。"
								/>
							{:else if rulesLoading}
								<ul class="space-y-1.5 px-2 pt-2" aria-busy="true" aria-label="正在载入番剧规则">
									{#each ['a', 'b', 'c'] as key (key)}
										<li class="flex items-center gap-2 rounded-tile px-2 py-2.5">
											<Spinner class="size-3.5 shrink-0 text-label-3" label="正在载入规则" />
											<div class="skeleton h-3 w-1/3 rounded-full"></div>
										</li>
									{/each}
								</ul>
							{:else if rulesProblem === 'error'}
								{@const failure = describeAnimeError(animeRulesStore.error)}
								<EmptyState icon={WarningCircle} title={failure.title} description={failure.detail}>
									{#snippet action()}
										<button
											type="button"
											onclick={() => subject && void begin(subject)}
											class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
										>
											重试
										</button>
									{/snippet}
								</EmptyState>
							{:else if rulesProblem === 'none'}
								<EmptyState
									icon={SlidersHorizontal}
									title="还没有启用的番剧规则"
									description="番剧由已安装的规则负责搜索与播放。去设置里装一条 Kazumi 兼容规则并启用，再回来打开这部番剧。"
								>
									{#snippet action()}
										<button
											type="button"
											onclick={openSettings}
											class="press inline-flex h-8 items-center gap-1.5 rounded-[8px] bg-accent px-3.5 text-[12px] font-semibold text-accent-label"
										>
											打开设置
										</button>
									{/snippet}
								</EmptyState>
							{:else if searching}
								<ul class="space-y-1.5 px-2 pt-2" aria-busy="true" aria-label="正在搜索番剧">
									{#each Array.from({ length: Math.max(requested, 2) }, (_, index) => `r${index}`) as key (key)}
										<li class="rounded-tile px-2 py-2.5">
											<div class="flex items-center gap-2">
												<Spinner class="size-3.5 shrink-0 text-label-3" label="正在搜索" />
												<div class="skeleton h-3 w-1/3 rounded-full"></div>
											</div>
											<div class="mt-2.5 space-y-2 pl-5">
												<div class="skeleton h-2.5 w-2/3 rounded-full"></div>
												<div class="skeleton h-2.5 w-1/2 rounded-full"></div>
											</div>
										</li>
									{/each}
								</ul>
							{:else if searchError}
								<EmptyState
									icon={WarningCircle}
									title={searchFailure.title}
									description={searchFailure.detail}
								>
									{#snippet action()}
										<button
											type="button"
											onclick={() => subject && void begin(subject)}
											class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
										>
											重试
										</button>
									{/snippet}
								</EmptyState>
							{:else if totalItems === 0}
								<EmptyState
									icon={MagnifyingGlass}
									title={`没有找到「${subject.title}」`}
									description="不同站点收的番剧不一样。换个更短的名字，或在设置里多启用一条规则再试。"
								>
									{#snippet action()}
										<button
											type="button"
											onclick={() => subject && void begin(subject)}
											class="press inline-flex h-8 items-center rounded-[8px] border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
										>
											重试
										</button>
									{/snippet}
								</EmptyState>
							{:else}
								<ul class="space-y-1.5">
									{#each outcomes as outcome (outcome.ruleId)}
										{@const failure = outcome.error ? describeAnimeError(outcome.error) : null}
										<li>
											<section
												class="rounded-tile bg-fill/30 px-2 pt-1.5 pb-1"
												aria-labelledby={`anime-rule-${outcome.ruleId}`}
											>
												<header class="flex min-h-8 items-center gap-2 px-1.5">
													{#if retrying.has(outcome.ruleId)}
														<Spinner class="size-3 shrink-0 text-label-3" label="正在重试" />
													{:else}
														<span
															class="size-1.5 shrink-0 rounded-full"
															class:bg-good={outcome.items.length > 0}
															class:bg-label-4={outcome.items.length === 0}
															aria-hidden="true"
														></span>
													{/if}
													<h4
														id={`anime-rule-${outcome.ruleId}`}
														class="min-w-0 truncate text-[12px] font-semibold text-label"
													>
														{outcome.ruleName}
													</h4>
													<span class="tnum shrink-0 text-[10px] text-label-3">
														{outcome.error ? '失败' : `${outcome.items.length} 个`}
													</span>
													{#if outcome.elapsedMs > 0}
														<span class="tnum ml-auto shrink-0 text-[10px] text-label-3">
															{formatElapsed(outcome.elapsedMs)}
														</span>
													{/if}
												</header>

												{#if failure}
													<div class="px-1.5 pb-2">
														<p class="text-[11.5px] font-medium text-label">{failure.title}</p>
														<p class="mt-0.5 text-[10.5px] leading-relaxed text-label-3">
															{failure.detail}
														</p>
														<button
															type="button"
															onclick={() => void retryRule(outcome)}
															disabled={retrying.has(outcome.ruleId)}
															class="press mt-1.5 inline-flex h-7 items-center rounded-full border border-sep bg-fill/60 px-2.5 text-[10.5px] font-medium text-label transition-colors hover:bg-fill-2 disabled:opacity-40 pointer-coarse:h-11"
														>
															只重试这条规则
														</button>
													</div>
												{:else if outcome.items.length === 0}
													<p class="px-1.5 pb-2 text-[10.5px] leading-relaxed text-label-3">
														这条规则没有匹配到「{subject.title}」。
													</p>
												{:else}
													<ul>
														{#each visibleItems(outcome) as item (item.source)}
															<li>
																<button
																	type="button"
																	onclick={() => chooseHit(outcome, item)}
																	class="group flex min-h-9 w-full min-w-0 items-center gap-2 rounded-[8px] px-1.5 py-1.5 text-left transition-colors hover:bg-fill focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent pointer-coarse:min-h-11"
																>
																	<span class="min-w-0 flex-1 truncate text-[12px] text-label">
																		{item.name}
																	</span>
																	{#if hostOf(item.source)}
																		<span
																			class="hidden max-w-[7.5rem] shrink-0 truncate text-[10px] text-label-3 sm:block"
																		>
																			{hostOf(item.source)}
																		</span>
																	{/if}
																	<CaretRight
																		size={10}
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
															onclick={() => toggleExpanded(outcome.ruleId)}
															class="press min-h-8 w-full rounded-[8px] px-1.5 py-1.5 text-left text-[10.5px] font-medium text-label-3 transition-colors hover:bg-fill hover:text-label pointer-coarse:min-h-11"
														>
															{expanded.has(outcome.ruleId)
																? '收起'
																: `还有 ${outcome.items.length - VISIBLE_HITS} 个结果`}
														</button>
													{/if}
												{/if}
											</section>
										</li>
									{/each}
								</ul>
							{/if}
						</div>

						<div
							class="edge-fade edge-fade-t top-0 max-md:hidden"
							style="--edge-color: var(--bg-elev)"
							data-visible={sourceFade.start}
							aria-hidden="true"
						></div>
						<div
							class="edge-fade edge-fade-b bottom-0 max-md:hidden"
							style="--edge-color: var(--bg-elev)"
							data-visible={sourceFade.end}
							aria-hidden="true"
						></div>
					</div>

					<div class="flex flex-wrap items-center gap-x-1.5 gap-y-1 px-5 py-2.5">
						<p class="text-[10px] text-label-3">
							{desktop ? '片源由已启用的番剧规则提供' : '片源由桌面端的番剧规则提供'}
						</p>
						{#if desktop && animeRulesStore.loaded}
							<button
								type="button"
								onclick={openSettings}
								class="press ml-auto text-[10px] font-medium text-label-3 transition-colors hover:text-label pointer-coarse:inline-flex pointer-coarse:h-11 pointer-coarse:items-center"
							>
								管理规则
							</button>
						{/if}
					</div>
				</div>
			</div>
		</div>
	{/if}
</dialog>

{#if playback}
	<AnimePlayer
		ruleId={playback.ruleId}
		ruleName={playback.ruleName}
		title={playback.title}
		roads={playback.roads}
		roadIndex={playback.roadIndex}
		episodeIndex={playback.episodeIndex}
		subjectId={playback.subjectId}
		subjectTitle={playback.subjectTitle}
		subjectCover={playback.subjectCover}
		onclose={stopPlayback}
		onprogress={(roadPosition, episode) => {
			if (played) played = { ...played, road: roadPosition, episode };
		}}
	/>
{/if}
