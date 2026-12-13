<script lang="ts">
	/**
	 * 番剧 results for `/search`.
	 *
	 * One keyword goes to Bangumi; the answer is a poster grid, not source rows,
	 * because a Bangumi subject is resolved to playable rules later. Filters are
	 * /browse's job, so this surface is only the term: the URL's `?q=` is the
	 * single input, which keeps the toolbar, both tabs and a shared link in sync.
	 */
	import { page } from '$app/state';
	import { FilmSlate, MagnifyingGlass, WarningCircle } from 'phosphor-svelte';
	import { BangumiError, searchSubjects, type BangumiSubject } from '#lib/api/bangumi';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import PosterCard from '#lib/ui/PosterCard.svelte';
	import AnimeSourcesOverlay, { type AnimePlayed } from './AnimeSourcesOverlay.svelte';

	/* One screen of results; the browse grid's own page size. */
	const LIMIT = 24;
	const skeletonKeys = Array.from({ length: 12 }, (_, index) => `skeleton-${index}`);

	/* The toolbar writes `?q=`; this surface only reads it. */
	const q = $derived((page.url.searchParams.get('q') ?? '').trim());

	let items = $state<BangumiSubject[]>([]);
	let loading = $state(false);
	let failed = $state('');
	/* The term the current `items` (or `failed`) belong to. */
	let loaded = $state('');
	let token = 0;

	let selected = $state<BangumiSubject | null>(null);
	let overlayOpen = $state(false);
	let lastPlayed = $state<AnimePlayed | null>(null);

	async function load(term: string) {
		const current = ++token;
		const cleaned = term.trim();

		/* An empty keyword is not a search: no request, no stale posters. */
		if (!cleaned) {
			items = [];
			loading = false;
			failed = '';
			loaded = '';
			return;
		}

		loading = true;
		failed = '';

		try {
			const results = await searchSubjects({ keyword: cleaned, limit: LIMIT });
			/* A newer term has landed: this answer is already stale. */
			if (current !== token) return;
			/* A subject without artwork has no card to draw. */
			items = results.filter((subject) => subject.cover);
			loaded = cleaned;
		} catch (error) {
			if (current !== token) return;
			console.error('[AnimeSearchResults] Failed to search Bangumi:', error);
			items = [];
			loaded = cleaned;
			failed = error instanceof BangumiError ? error.message : '番剧搜索失败，请稍后重试。';
		} finally {
			if (current === token) loading = false;
		}
	}

	/* The URL is the only trigger: a typed term, a tab switch or a link. */
	let started = false;
	$effect(() => {
		const term = q;
		if (!started) {
			started = true;
			void load(term);
			return;
		}
		if (term !== loaded) void load(term);
	});

	function ratingOf(subject: BangumiSubject): string {
		return subject.score > 0 ? subject.score.toFixed(1) : '';
	}

	function yearOf(subject: BangumiSubject): string {
		return subject.airDate.slice(0, 4);
	}

	function genreOf(subject: BangumiSubject): string {
		return subject.platform || subject.tags[0] || '番剧';
	}

	function subOf(subject: BangumiSubject): string {
		return subject.eps > 0 ? `${subject.eps} 集` : '';
	}

	function openSubject(subject: BangumiSubject) {
		selected = subject;
		overlayOpen = true;
	}
</script>

{#if !q}
	<EmptyState
		icon={MagnifyingGlass}
		title="输入番剧名开始查找"
		description="在上面的搜索框输入中文或日文番剧名，按回车搜索 Bangumi 目录。"
	/>
{:else if loading}
	<div
		class="grid grid-cols-3 gap-x-3 gap-y-5 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7"
		aria-busy="true"
		aria-label="正在搜索番剧"
	>
		{#each skeletonKeys as key (key)}
			<div>
				<div class="skeleton aspect-2/3 w-full rounded-tile"></div>
				<div class="skeleton mt-2 h-3 w-3/4 rounded-full"></div>
				<div class="skeleton mt-1.5 h-2.5 w-1/2 rounded-full"></div>
			</div>
		{/each}
	</div>
{:else if failed}
	<div
		class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[10px] border border-sep bg-fill/40 px-3.5 py-3"
	>
		<WarningCircle size={16} class="shrink-0 text-label-3" aria-hidden="true" />
		<div class="min-w-0 flex-1">
			<p class="text-[12px] font-medium text-label">取不到番剧结果</p>
			<p class="mt-0.5 text-[11px] leading-relaxed text-label-3">{failed}</p>
		</div>
		<button
			type="button"
			onclick={() => void load(q)}
			class="tap press inline-flex h-9 shrink-0 items-center rounded-full border border-sep bg-fill/60 px-3.5 text-[12px] font-medium text-label transition-colors hover:bg-fill-2"
		>
			重试
		</button>
	</div>
{:else if items.length === 0}
	<EmptyState
		icon={FilmSlate}
		title={`没有找到「${loaded}」`}
		description="换个更短的关键词再试试，或者去浏览页按标签翻找。"
	/>
{:else}
	<p class="mb-3 text-[11px] text-label-3">
		<span class="font-medium text-label">{items.length}</span> 部番剧 · Bangumi 目录
	</p>

	<!-- The browse 番剧 grid's rhythm: three across a phone, one more per breakpoint. -->
	<div
		class="grid grid-cols-3 gap-x-3 gap-y-5 sm:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7"
	>
		{#each items as subject (subject.id)}
			<PosterCard
				title={subject.title}
				art={subject.cover}
				rating={ratingOf(subject)}
				year={yearOf(subject)}
				genre={genreOf(subject)}
				sub={subOf(subject)}
				onclick={() => openSubject(subject)}
			/>
		{/each}
	</div>
{/if}

<AnimeSourcesOverlay bind:open={overlayOpen} subject={selected} bind:played={lastPlayed} />
