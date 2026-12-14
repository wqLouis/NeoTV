/**
 * Offline downloads: the wire shape the Rust downloader answers with, and the
 * four commands a surface needs to drive it.
 *
 * `download_start` returns the queue entry immediately and the file appears
 * later, so nothing here is push-based — a caller that wants live progress
 * polls `download_list` and stops when its surface goes away.
 */
import { invoke, isTauri } from '@tauri-apps/api/core';

export type DownloadState = 'queued' | 'downloading' | 'completed' | 'failed' | 'cancelled';

export interface DownloadItem {
	id: string;
	title: string;
	/** Absent optional fields arrive as `null` from `Option<T>`. */
	source?: string | null;
	cover?: string | null;
	episode?: string | null;
	/** Absolute path of the finished file; empty until the state is `completed`. */
	path: string;
	/** Bytes written so far while running, final file size once completed. */
	size: number;
	duration?: number | null;
	state: DownloadState;
	/** 0 – 1. */
	progress: number;
	segments_done: number;
	segments_total: number;
	error?: string | null;
	/** Unix seconds. */
	created_at: number;
}

export interface DownloadRequest {
	/** The episode's own `.m3u8` address, before the player rewrites it. */
	url: string;
	title: string;
	source?: string;
	cover?: string;
	/** Episode label, e.g. `第03集`; omitted for films. */
	episode?: string;
	/**
	 * UA / referer the host insists on. A 番剧 stream reached through a Kazumi
	 * rule carries them, and the downloader sends them with the playlist, its
	 * variants, the AES key and every segment.
	 */
	headers?: Record<string, string>;
}

export const DOWNLOAD_STATE_LABELS: Record<DownloadState, string> = {
	queued: '排队中',
	downloading: '下载中',
	completed: '已下载',
	failed: '失败',
	cancelled: '已取消'
};

/** Queued counts as running: it has not started moving bytes yet, but it will. */
export function isDownloadRunning(item: DownloadItem): boolean {
	return item.state === 'queued' || item.state === 'downloading';
}

/**
 * One download is `(title, source, episode)`: the same episode reached through
 * two lines stays two files, which is what the folder will hold.
 */
export function downloadKey(item: {
	title: string;
	source?: string | null;
	episode?: string | null;
}): string {
	return JSON.stringify([item.title, item.source ?? null, item.episode ?? null]);
}

function message(error: unknown): string {
	if (typeof error === 'string') return error;
	if (error instanceof Error) return error.message;
	return '下载命令没有返回结果';
}

export async function listDownloads(): Promise<DownloadItem[]> {
	return await invoke<DownloadItem[]>('download_list');
}

export async function startDownload(request: DownloadRequest): Promise<DownloadItem> {
	if (!isTauri()) throw new Error('需要在桌面客户端中下载');
	return await invoke<DownloadItem>('download_start', { request });
}

export async function cancelDownload(id: string): Promise<void> {
	await invoke('download_cancel', { id });
}

export async function resumeDownload(id: string): Promise<DownloadItem> {
	if (!isTauri()) throw new Error('需要在桌面客户端中下载');
	return await invoke<DownloadItem>('download_resume', { id });
}

/** Refused while the task is running; cancel first. */
export async function removeDownload(id: string): Promise<void> {
	await invoke('download_remove', { id });
}

export interface DownloadFolder {
	/** The folder new downloads are written to. */
	path: string;
	/** What the platform picks when no folder has been chosen. */
	defaultPath: string;
	/** True once the viewer picked a folder of their own. */
	custom: boolean;
}

/** Where downloads go, and the default the viewer can fall back to. */
export async function downloadFolder(): Promise<DownloadFolder> {
	return await invoke<DownloadFolder>('download_directory');
}

/**
 * Picks the folder new downloads are written to; `null` restores the platform
 * default. Answers with the folder now in use, so the caller never has to guess
 * (a folder that no longer exists falls back instead of failing).
 */
export async function setDownloadDirectory(path: string | null): Promise<string> {
	return await invoke<string>('download_set_directory', { path });
}

/** The folder picker the settings row opens. Desktop only: Android writes
 *  downloads into the app's own storage, where a folder choice is meaningless. */
export async function pickDownloadFolder(): Promise<string | null> {
	const { open } = await import('@tauri-apps/plugin-dialog');
	const chosen = await open({
		directory: true,
		multiple: false,
		title: '选择下载位置'
	});
	return typeof chosen === 'string' ? chosen : null;
}

export { message as downloadErrorMessage };
