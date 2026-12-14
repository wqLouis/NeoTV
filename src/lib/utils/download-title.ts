/**
 * “Download this title” without opening the player.
 *
 * A poster or a 线路 row knows a title, not a playlist: the episode address only
 * exists after the source's detail endpoint is read. This module does that one
 * hop — detail → `vod_play_url` → the first HLS episode — and hands it to the
 * downloader, so 右键 → 下载 and the button in the source panel share one path.
 *
 * Nothing is guessed twice: a title search walks the result list until a line
 * answers with a playlist, and a chosen line is used as it is.
 */
import { isTauri } from '@tauri-apps/api/core';
import { getVideoDetail, parsePlayUrl, search, type SearchResult } from '#lib/api/search';
import { settingsStore } from '#lib/stores/settings.svelte';
import { downloadsStore } from '#lib/stores/downloads.svelte';
import type { DownloadItem } from '#lib/api/downloads';

/** The minimum a result has to carry to be resolvable. */
/** What a caller gets back: the queue entry, and whether it was already there. */
export interface DownloadResult {
	item: DownloadItem;
	/** True when this episode was already queued, running or on disk. */
	existing: boolean;
}

export interface DownloadableSource {
	source_code: string;
	source_name?: string;
	vod_id: string;
	vod_name?: string;
	vod_pic?: string;
}

/** One playable episode of a line, as the downloader takes it. */
export interface Episode {
	episode: string;
	url: string;
}

/** What a batch of chosen episodes did. */
export interface BatchResult {
	/** Handed to the downloader just now. */
	queued: number;
	/** Already queued, running or on disk. */
	existing: number;
	/** No playlist on this line (or the request failed). */
	failed: number;
}

/** How many search results a title download tries before giving up. */
const SEARCH_ATTEMPTS = 6;

function customUrlFor(code: string): string | undefined {
	if (!code.startsWith('custom_')) return undefined;
	return settingsStore.customApis[Number(code.slice('custom_'.length))]?.api;
}

/**
 * A custom source is stored by index (`custom_0`), and `getVideoDetail` takes
 * its endpoint as the `'custom'` source: the caller that holds the URL is the
 * one that knows which API to ask.
 */
function detailTarget(source: DownloadableSource): { id: string; code: string; custom?: string } {
	const custom = customUrlFor(source.source_code);
	return { id: source.vod_id, code: custom ? 'custom' : source.source_code, custom };
}

/** The downloader only walks HLS playlists, so that is the only address worth handing over. */
function isPlaylist(url: string): boolean {
	return /m3u8/i.test(url.split('$$$')[0].split('#')[0]);
}

/** Episodes of one line, in the order the source lists them. */
export async function resolveEpisodes(source: DownloadableSource): Promise<Episode[]> {
	const { id, code, custom } = detailTarget(source);
	const detail = await getVideoDetail(id, code, custom);
	const video = detail?.list?.[0];
	if (!video?.vod_play_url) return [];
	return parsePlayUrl(video.vod_play_url)
		.map((episode) => ({
			episode: episode.episode || source.vod_name || '正片',
			url: episode.url.split('$$$')[0].split('#')[0].trim()
		}))
		.filter((episode) => isPlaylist(episode.url));
}

/**
 * The first line of a group that answers with a playlist.
 *
 * The source panel's 下载 button asks the group, not one row: the fastest line
 * can answer with a page or a direct MP4 while a slower one has a real HLS
 * playlist, and 右键 → 下载 already walks the sources the same way. Only when no
 * line answers does the caller report that the film has nothing to fetch.
 */
export async function resolvePlayableSource<T extends DownloadableSource>(
	sources: T[]
): Promise<{ source: T; episodes: Episode[] } | null> {
	for (const source of sources) {
		try {
			const episodes = await resolveEpisodes(source);
			if (episodes.length > 0) return { source, episodes };
		} catch (cause) {
			console.warn('[Downloads] line could not be resolved:', source.source_code, cause);
		}
	}
	return null;
}

/**
 * Downloads one line's first playable episode: 第01集 for a series, 正片 for a
 * film. Throws a sentence the UI can show when the line has nothing to fetch.
 */
export async function downloadFromSource(options: {
	title: string;
	cover?: string;
	source: DownloadableSource;
	episodeIndex?: number;
}): Promise<DownloadResult> {
	if (!isTauri()) throw new Error('需要在桌面客户端中下载');
	const { title, cover, source } = options;

	const episodes = await resolveEpisodes(source);
	const episode = episodes[options.episodeIndex ?? 0];
	if (!episode) throw new Error('这条线路没有可以直接下载的播放列表');

	/* Asking twice is not two downloads: the list already knows this episode. */
	await downloadsStore.ensureLoaded();
	const known = downloadsStore.find({
		title,
		source: source.source_code,
		episode: episode.episode
	});
	if (known) return { item: known, existing: true };

	const item = await downloadsStore.start({
		url: episode.url,
		title,
		source: source.source_code,
		cover: cover || source.vod_pic || undefined,
		episode: episode.episode
	});
	return { item, existing: false };
}

/**
 * Queues the chosen episodes of one line. The picker hands over indices, so the
 * batch keeps the line's own order; episodes already in the list are counted
 * instead of fetched twice, and one episode that refuses to start does not stop
 * the rest of the batch.
 */
export async function downloadEpisodes(options: {
	title: string;
	cover?: string;
	source: DownloadableSource;
	episodes: Episode[];
	indices: number[];
}): Promise<BatchResult> {
	if (!isTauri()) throw new Error('需要在桌面客户端中下载');
	const { title, cover, source, episodes, indices } = options;
	const result: BatchResult = { queued: 0, existing: 0, failed: 0 };

	await downloadsStore.ensureLoaded();
	for (const index of indices) {
		const episode = episodes[index];
		if (!episode) {
			result.failed += 1;
			continue;
		}
		const known = downloadsStore.find({
			title,
			source: source.source_code,
			episode: episode.episode
		});
		if (known) {
			result.existing += 1;
			continue;
		}
		try {
			await downloadsStore.start({
				url: episode.url,
				title,
				source: source.source_code,
				cover: cover || source.vod_pic || undefined,
				episode: episode.episode
			});
			result.queued += 1;
		} catch (cause) {
			console.error('[Downloads] episode failed to start:', cause);
			result.failed += 1;
		}
	}

	return result;
}

/**
 * Downloads a title from whichever line answers first. The search runs with the
 * viewer's own sources and filters, so the file comes from a source they already
 * trust; lines that answer without a playlist are skipped rather than reported.
 */
export async function downloadTitle(options: {
	title: string;
	cover?: string;
}): Promise<DownloadResult> {
	if (!isTauri()) throw new Error('需要在桌面客户端中下载');
	const { title, cover } = options;

	const results: SearchResult[] = await search(
		title,
		settingsStore.selectedApis,
		settingsStore.customApis,
		settingsStore.yellowFilterEnabled,
		settingsStore.commentaryFilterEnabled
	);
	if (results.length === 0) throw new Error('没有找到可下载的片源');

	let lastError: unknown = null;
	/* One line per source is enough: a second result from the same source is a
	   different cut of the same film, not a different supply of playlists. */
	const tried = new Set<string>();
	for (const result of results) {
		if (tried.has(result.source_code)) continue;
		tried.add(result.source_code);
		if (tried.size > SEARCH_ATTEMPTS) break;
		try {
			return await downloadFromSource({ title, cover, source: result });
		} catch (error) {
			lastError = error;
		}
	}

	throw lastError instanceof Error ? lastError : new Error('这条片子暂时没有可下载的线路');
}
