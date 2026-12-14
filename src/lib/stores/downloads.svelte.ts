import { isTauri } from '@tauri-apps/api/core';
import {
	cancelDownload,
	downloadErrorMessage,
	downloadFolder,
	downloadKey,
	isDownloadRunning,
	listDownloads,
	removeDownload,
	resumeDownload,
	setDownloadDirectory,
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
/**
 * The Android host's foreground-service switch. A downloader lives in the app
 * process, so the system may stop it the moment the app leaves the screen;
 * saying "downloads are running" raises the service that keeps the process
 * alive, and saying the last one settled gives it back. Absent on every other
 * platform (and in the browser preview), where nothing can suspend the work.
 */
interface DownloadHost {
	setDownloading?: (active: boolean, label: string) => void;
}

function downloadHost(): DownloadHost | null {
	if (typeof window === 'undefined') return null;
	const candidate = (window as unknown as { NeoTVAndroid?: DownloadHost }).NeoTVAndroid;
	return candidate && typeof candidate.setDownloading === 'function' ? candidate : null;
}

/** How often the store re-reads the queue while something is running. */
const RUNNING_POLL = 2500;

function createDownloadsStore() {
	let items = $state<DownloadItem[]>([]);
	let directory = $state('');
	let defaultDirectory = $state('');
	let customDirectory = $state(false);
	let loading = $state(false);
	let refreshing = $state(false);
	let loaded = $state(false);
	let error = $state<string | null>(null);
	/* What the host was last told; only changes are sent over the bridge. */
	let serviceLabel = '';
	let runningTimer: ReturnType<typeof setTimeout> | null = null;

	/**
	 * Keeps the host's foreground service in step with the queue, and keeps
	 * polling while anything runs — which is how the service is lowered when the
	 * last file lands, even if no 下载 surface is on screen.
	 */
	function syncBackground() {
		const running = items.filter(isDownloadRunning).length;
		const label = running > 0 ? `正在下载 ${running} 个影片` : '';
		if (label !== serviceLabel) {
			const host = downloadHost();
			if (host) {
				try {
					host.setDownloading?.(running > 0, label);
				} catch (cause) {
					console.warn('[Downloads] foreground service failed:', cause);
				}
			}
			serviceLabel = label;
		}

		if (running === 0) {
			if (runningTimer !== null) clearTimeout(runningTimer);
			runningTimer = null;
			return;
		}
		if (runningTimer !== null) return;
		runningTimer = setTimeout(async () => {
			runningTimer = null;
			await refresh();
		}, RUNNING_POLL);
	}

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
			syncBackground();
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
			syncBackground();
		}
	}

	async function ensureLoaded(): Promise<void> {
		if (loaded || loading) return;
		await load();
	}

	async function loadDirectory(force = false): Promise<void> {
		if (!isTauri() || (directory && !force)) return;
		try {
			const folder = await downloadFolder();
			directory = folder.path;
			defaultDirectory = folder.defaultPath;
			customDirectory = folder.custom;
		} catch (cause) {
			console.error('[Downloads] download_directory failed:', cause);
		}
	}

	/**
	 * Sets the folder new downloads land in; the list follows it. Finished files
	 * stay in the folder they were written to, and the list keeps reading both.
	 */
	async function chooseDirectory(path: string | null): Promise<string> {
		directory = await setDownloadDirectory(path);
		await loadDirectory(true);
		await refresh();
		return directory;
	}

	async function start(request: DownloadRequest): Promise<DownloadItem> {
		const item = await startDownload(request);
		items = arrange([item, ...items.filter((existing) => existing.id !== item.id)]);
		loaded = true;
		syncBackground();
		return item;
	}

	async function cancel(id: string): Promise<void> {
		await cancelDownload(id);
		await refresh();
	}

	async function resume(id: string): Promise<DownloadItem> {
		const item = await resumeDownload(id);
		items = arrange([item, ...items.filter((existing) => existing.id !== item.id)]);
		loaded = true;
		syncBackground();
		return item;
	}

	async function remove(id: string): Promise<void> {
		await removeDownload(id);
		items = items.filter((item) => item.id !== id);
		syncBackground();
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
		get defaultDirectory() {
			return defaultDirectory;
		},
		get customDirectory() {
			return customDirectory;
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
		chooseDirectory,
		start,
		cancel,
		resume,
		remove,
		find
	};
}

export const downloadsStore = createDownloadsStore();
