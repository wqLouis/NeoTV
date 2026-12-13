/**
 * Open a downloaded file, or the folder it lives in.
 *
 * Two platforms, two routes:
 *
 * - Desktop: `plugin:shell|open`, registered by `tauri_plugin_shell::init()`
 *   under the `shell:allow-open` capability. Its JavaScript package is not a
 *   dependency of this app, so the command is invoked directly —
 *   `plugin:shell|open` is exactly what `@tauri-apps/plugin-shell`'s `open()`
 *   calls underneath.
 * - Android: the shell plugin cannot open an app-private path, and downloads
 *   live under the app's data directory there. The host hands them out through
 *   its FileProvider instead (MainActivity.kt → `NeoTVAndroid.openFile` /
 *   `openFolder`), so the system player and file manager can read them.
 *
 * Every call returns `false` instead of throwing: a path that cannot be opened
 * is a degraded state, not an error the moment deserves. The caller falls back
 * to the explanation the downloads screen already carries.
 */
import { invoke, isTauri } from '@tauri-apps/api/core';

interface AndroidHost {
	openFile(path: string): boolean;
	openFolder(path: string): boolean;
}

function androidHost(): AndroidHost | null {
	if (typeof window === 'undefined') return null;
	const candidate = (window as unknown as { NeoTVAndroid?: Partial<AndroidHost> }).NeoTVAndroid;
	if (!candidate) return null;
	if (typeof candidate.openFile !== 'function' || typeof candidate.openFolder !== 'function') {
		return null;
	}
	return candidate as AndroidHost;
}

/**
 * True on the Android app, where the host owns file access. Screens use it to
 * say where downloads are stored instead of offering a folder the system has
 * no manager for.
 */
export function isAndroidHost(): boolean {
	return androidHost() !== null;
}

async function shellOpen(path: string): Promise<boolean> {
	try {
		await invoke('plugin:shell|open', { path });
		return true;
	} catch (error) {
		console.warn('[Reveal] shell open failed:', error);
		return false;
	}
}

/** Open a downloaded file in whatever the device plays videos with. */
export async function openFile(path: string): Promise<boolean> {
	if (!path) return false;
	const host = androidHost();
	if (host) {
		try {
			return host.openFile(path);
		} catch (error) {
			console.warn('[Reveal] Android openFile failed:', error);
			return false;
		}
	}
	if (!isTauri()) return false;
	return shellOpen(path);
}

/** Open the folder a download lives in; Android usually cannot, it is app-private. */
export async function openFolder(path: string): Promise<boolean> {
	if (!path) return false;
	const host = androidHost();
	if (host) {
		try {
			return host.openFolder(path);
		} catch (error) {
			console.warn('[Reveal] Android openFolder failed:', error);
			return false;
		}
	}
	if (!isTauri()) return false;
	return shellOpen(path);
}

/**
 * Reveal a path without knowing whether it is a file or a folder. Kept for
 * callers that hold only a string; Android takes the file route because the
 * folder is the rarer case and both fail to `false` anyway.
 */
export async function openPath(path: string): Promise<boolean> {
	return openFile(path);
}
