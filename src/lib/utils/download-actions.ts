/**
 * 右键 → 下载, on a poster.
 *
 * Opens the detailed download configuration dialog so the viewer can verify
 * the title, compare available sources/lines, and select the exact episodes
 * before any download begins.
 */
import { isTauri } from '@tauri-apps/api/core';
import { toast } from 'svelte-sonner';
import { downloadSheet } from '#lib/stores/download-sheet.svelte';

export function downloadSubjectFromMenu(subject: {
	title: string;
	cover?: string;
	cover_url?: string;
}): void {
	if (!isTauri()) {
		toast.error('下载只在桌面客户端中可用');
		return;
	}
	downloadSheet.show(subject);
}
