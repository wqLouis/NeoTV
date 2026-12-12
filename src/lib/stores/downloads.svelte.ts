import { isTauri } from '@tauri-apps/api/core';
import {
	cancelDownload,
	downloadDirectory,
	downloadErrorMessage,
	downloadKey,
	isDownloadRunning,
	listDownloads,
	removeDownload,
	startDownload,
	type DownloadItem,
	type DownloadRequest
} from '#lib/api/downloads';

/**
 * The downloads list, shared by the 下载 surface and the player.
 *
 * Nothing here polls on its own: the page owns the cadence (there are no push
 * events), and the player only reads one snapshot so its download button can
 * say whether the episode is already in the folder.
 */
function createDownloadsStore() {
	let items = $state<DownloadItem[]>([]);
	let directory = $state('');
	let loading = $state(false);
	let refreshing = $state(false);
	let loaded = $state(false);
	let error = $state<string | null>(null);

	/** Running first, newest first inside each group: the live work is the news. */
	function arrange(next: DownloadItem[]): DownloadItem[] {
		const running = next.filter(isDownloadRunning);
		const settled = next.filter((item) => !isDownloadRunning(item));
		const byDate = (a: DownloadItem, b: DownloadItem) => b.created_at - a.created_at;
		return [...running.sort(byDate), ...settled.sort(byDate)];
	}

	async function load(): Promise<boolean> {
		if (!isTauri()) {
			loaded = true;
			return false;
		}
		loading = !loaded;
		try {
			items = arrange(await listDownloads());
			error = null;
			loaded = true;
			return true;
		} catch (cause) {
			error = downloadErrorMessage(cause);
			console.error('[Downloads] download_list failed:', cause);
			/* The first load failed with nothing on screen, so stop showing
			   skeletons for a list that is never coming. */
			loaded = true;
			return false;
		} finally {
			loading = false;
		}
	}

	/** Poll-shaped refresh: never overlaps itself, never flashes the skeleton. */
	async function refresh(): Promise<boolean> {
		if (!isTauri() || refreshing) return false;
		refreshing = true;
		if (!loaded) loading = true;
		try {
			items = arrange(await listDownloads());
			error = null;
			loaded = true;
			return true;
		} catch (cause) {
			error = downloadErrorMessage(cause);
			return false;
		} finally {
			refreshing = false;
			loading = false;
		}
	}

	async function ensureLoaded(): Promise<void> {
		if (loaded || loading) return;
		await load();
	}

	async function loadDirectory(): Promise<void> {
		if (!isTauri() || directory) return;
		try {
			directory = await downloadDirectory();
		} catch (cause) {
			console.error('[Downloads] download_directory failed:', cause);
		}
	}

	async function start(request: DownloadRequest): Promise<DownloadItem> {
		const item = await startDownload(request);
		items = arrange([item, ...items.filter((existing) => existing.id !== item.id)]);
		loaded = true;
		return item;
	}

	async function cancel(id: string): Promise<void> {
		await cancelDownload(id);
		await refresh();
	}

	async function remove(id: string): Promise<void> {
		await removeDownload(id);
		items = items.filter((item) => item.id !== id);
	}

	function find(match: {
		title: string;
		source?: string | null;
		episode?: string | null;
	}): DownloadItem | undefined {
		const key = downloadKey(match);
		return items.find((item) => downloadKey(item) === key);
	}

	return {
		get items() {
			return items;
		},
		get directory() {
			return directory;
		},
		get loading() {
			return loading;
		},
		get refreshing() {
			return refreshing;
		},
		get loaded() {
			return loaded;
		},
		get error() {
			return error;
		},
		get runningCount() {
			return items.filter(isDownloadRunning).length;
		},
		get settledCount() {
			return items.filter((item) => !isDownloadRunning(item)).length;
		},
		refresh,
		ensureLoaded,
		loadDirectory,
		start,
		cancel,
		remove,
		find
	};
}

export const downloadsStore = createDownloadsStore();
