import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

/**
 * Switch between the app's own window chrome (frameless window + drawn traffic
 * lights) and the platform title bar. On Linux this also decides whether the
 * compositor draws resizing borders, so it is applied before the user sees it.
 */
export async function applyWindowDecorations(enabled: boolean) {
	if (!isTauri()) return;
	try {
		await getCurrentWindow().setDecorations(enabled);
	} catch (error) {
		console.error('[Window] Failed to set decorations:', error);
	}
}
