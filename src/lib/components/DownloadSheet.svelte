<script lang="ts">
	/**
	 * Global download configuration sheet driven by `downloadSheet`.
	 *
	 * Searches the viewer's enabled sources for the chosen title, lists every
	 * matched source so the user can switch lines freely, resolves episodes on
	 * demand (with per-source caching), and hands the confirmed selection to the
	 * native downloader.
	 */
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { toast } from 'svelte-sonner';
	import { search, type SearchResult } from '#lib/api/search';
	import { downloadErrorMessage } from '#lib/api/downloads';
	import { settingsStore } from '#lib/stores/settings.svelte';
	import { downloadsStore } from '#lib/stores/downloads.svelte';
	import { downloadSheet } from '#lib/stores/download-sheet.svelte';
	import { downloadEpisodes, resolveEpisodes, type Episode } from '#lib/utils/download-title';
	import { estimateHlsSize } from '#lib/utils/hls-estimate';
	import EpisodeDownloadPicker, {
		type PickableEpisode,
		type PickableSource
	} from '#lib/components/EpisodeDownloadPicker.svelte';

	let candidates = $state<SearchResult[]>([]);
	let selectedKey = $state('');
	let episodes = $state<Episode[]>([]);
	let loading = $state(false);
	let loadingText = $state('正在搜索片源…');
	let error = $state('');
	let estimatedEpisodeBytes = $state<number | null>(null);
	let estimatingSize = $state(false);

	let episodeCache: Record<string, Episode[]> = {};
	let searchGeneration = 0;
	let episodeGeneration = 0;
	let sizeGeneration = 0;

	$effect(() => {
		const open = downloadSheet.open;
		const sampleUrl = episodes[0]?.url;
		const gen = ++sizeGeneration;
		estimatedEpisodeBytes = null;
		estimatingSize = false;
		if (!open || !sampleUrl) return;
		estimatingSize = true;
		void estimateHlsSize(sampleUrl).then((bytes) => {
			if (gen !== sizeGeneration) return;
			estimatedEpisodeBytes = bytes;
			estimatingSize = false;
		});
	});

	function sourceKey(r: SearchResult): string {
		return `${r.source_code}:${r.vod_id}`;
	}

	const activeSource = $derived(
		candidates.find((c) => sourceKey(c) === selectedKey) ?? candidates[0] ?? null
	);

	const pickableSources = $derived<PickableSource[]>(
		candidates.map((c) => ({
			id: sourceKey(c),
			label: c.source_name || c.source_code,
			detail: c.vod_remarks || c.vod_year || undefined
		}))
	);

	const pickableEpisodes = $derived<PickableEpisode[]>(
		episodes.map((ep) => ({
			label: ep.episode,
			existing: Boolean(
				downloadSheet.subject &&
				activeSource &&
				downloadsStore.find({
					title: downloadSheet.subject.title,
					source: activeSource.source_code,
					episode: ep.episode
				})
			)
		}))
	);

	const summary = $derived.by(() => {
		if (!activeSource) return '';
		const parts: string[] = [];
		if (activeSource.vod_name && activeSource.vod_name !== downloadSheet.subject?.title) {
			parts.push(activeSource.vod_name);
		}
		if (activeSource.vod_remarks) parts.push(activeSource.vod_remarks);
		return parts.join(' · ');
	});

	$effect(() => {
		if (!downloadSheet.open || !downloadSheet.subject) return;
		const subject = downloadSheet.subject;
		const gen = ++searchGeneration;

		candidates = [];
		selectedKey = '';
		episodes = [];
		error = '';
		episodeCache = {};
		loading = true;
		loadingText = '正在搜索可下载片源…';

		void (async () => {
			try {
				await downloadsStore.ensureLoaded();
				const results = await search(
					subject.title,
					settingsStore.selectedApis,
					settingsStore.customApis,
					settingsStore.yellowFilterEnabled,
					settingsStore.commentaryFilterEnabled
				);
				if (gen !== searchGeneration || !downloadSheet.open) return;

				/* Deduplicate by source_code + vod_id and keep up to 12 cleanest matches. */
				const seen: Record<string, true> = {};
				const deduped: SearchResult[] = [];
				for (const item of results) {
					const key = sourceKey(item);
					if (seen[key]) continue;
					seen[key] = true;
					deduped.push(item);
					if (deduped.length >= 12) break;
				}

				if (deduped.length === 0) {
					loading = false;
					error = '没有找到可下载的片源';
					return;
				}

				candidates = deduped;
				/* Walk the first few sources until one answers with HLS episodes. */
				loadingText = '正在解析线路集数…';
				for (const candidate of deduped.slice(0, 6)) {
					if (gen !== searchGeneration || !downloadSheet.open) return;
					const key = sourceKey(candidate);
					selectedKey = key;
					try {
						const eps = await resolveEpisodes(candidate);
						if (gen !== searchGeneration || !downloadSheet.open) return;
						episodeCache[key] = eps;
						if (eps.length > 0) {
							episodes = eps;
							loading = false;
							return;
						}
					} catch (cause) {
						console.warn('[DownloadSheet] source resolve failed:', candidate.source_code, cause);
						episodeCache[key] = [];
					}
				}

				/* None of the first 6 had HLS playlists; stay on the first source so user can try others. */
				selectedKey = sourceKey(deduped[0]);
				episodes = episodeCache[selectedKey] ?? [];
				loading = false;
				error = '前几条线路均未提供可下载的播放列表';
			} catch (cause) {
				if (gen !== searchGeneration) return;
				loading = false;
				error = downloadErrorMessage(cause);
			}
		})();
	});

	async function handleSourceChange(key: string) {
		if (key === selectedKey) return;
		const target = candidates.find((c) => sourceKey(c) === key);
		if (!target) return;

		selectedKey = key;
		error = '';

		const cached = episodeCache[key];
		if (cached) {
			episodes = cached;
			loading = false;
			return;
		}

		const gen = ++episodeGeneration;
		loading = true;
		loadingText = `正在解析「${target.source_name || target.source_code}」…`;
		episodes = [];

		try {
			const eps = await resolveEpisodes(target);
			if (gen !== episodeGeneration || selectedKey !== key) return;
			episodeCache[key] = eps;
			episodes = eps;
		} catch (cause) {
			if (gen !== episodeGeneration || selectedKey !== key) return;
			error = downloadErrorMessage(cause);
		} finally {
			if (gen === episodeGeneration && selectedKey === key) {
				loading = false;
			}
		}
	}

	async function handleConfirm(indices: number[]) {
		const subject = downloadSheet.subject;
		const source = activeSource;
		if (!subject || !source) return;

		try {
			const result = await downloadEpisodes({
				title: subject.title,
				cover: subject.cover || source.vod_pic,
				source,
				episodes,
				indices
			});
			if (result.queued === 0 && result.existing === 0) {
				toast.error('无法开始下载', { description: '这些集没有可下载的播放列表。' });
				return;
			}
			const started = result.queued + result.existing;
			toast.success(result.queued > 1 ? `已加入 ${result.queued} 集下载` : '已加入下载', {
				description:
					result.failed > 0
						? `${subject.title} · ${result.failed} 集无法下载`
						: `${subject.title} · ${started} 集`,
				action: { label: '查看', onClick: () => void goto(resolve('/library?tab=downloads')) }
			});
		} catch (cause) {
			toast.error('无法下载这部影片', {
				description: downloadErrorMessage(cause)
			});
		}
	}
</script>

<EpisodeDownloadPicker
	bind:open={downloadSheet.open}
	title={downloadSheet.subject?.title || '未命名影片'}
	cover={downloadSheet.subject?.cover || activeSource?.vod_pic || ''}
	{summary}
	sources={pickableSources}
	selectedSourceId={selectedKey}
	onSourceChange={(id) => void handleSourceChange(id)}
	episodes={pickableEpisodes}
	{loading}
	{loadingText}
	{error}
	{estimatedEpisodeBytes}
	{estimatingSize}
	onconfirm={handleConfirm}
/>
