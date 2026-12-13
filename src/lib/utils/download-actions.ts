/**
 * 右键 → 下载, on a poster.
 *
 * A poster menu has no line and no episode, so this is the “just fetch it”
 * affordance: the title is searched with the viewer's own sources and the first
 * line that answers with a playlist is downloaded (第01集 for a series, 正片 for
 * a film). The line itself is still choosable — the download button inside the
 * source panel downloads the row under the pointer.
 */
import { isTauri } from '@tauri-apps/api/core';
import { toast } from 'svelte-sonner';
import { downloadErrorMessage } from '#lib/api/downloads';
import { downloadTitle } from '#lib/utils/download-title';

/** One menu-triggered lookup at a time: the search is network-bound and visible. */
let busy = false;

export async function downloadSubjectFromMenu(subject: {
	title: string;
	cover?: string;
	cover_url?: string;
}): Promise<void> {
	if (!isTauri()) {
		toast.error('下载只在桌面客户端中可用');
		return;
	}
	if (busy) {
		toast.info('正在查找可下载的线路…');
		return;
	}

	busy = true;
	const toastId = toast.loading('正在查找可下载的线路…', { description: subject.title });
	try {
		const { item, existing } = await downloadTitle({
			title: subject.title,
			cover: subject.cover_url || subject.cover
		});
		toast.success(existing ? '这一集已在下载列表中' : '已加入下载', {
			id: toastId,
			description: item.episode ? `${subject.title} · ${item.episode}` : subject.title
		});
	} catch (cause) {
		toast.error('无法下载这部影片', {
			id: toastId,
			description: downloadErrorMessage(cause)
		});
	} finally {
		busy = false;
	}
}
