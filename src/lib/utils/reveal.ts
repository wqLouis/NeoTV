/**
 * Reveal a file or a folder through the host's shell plugin.
 *
 * The Rust side registers `tauri_plugin_shell::init()` and the capability file
 * grants `shell:allow-open`. Its JavaScript package is not a dependency of this
 * app, so the command is invoked directly — `plugin:shell|open` is exactly what
 * `@tauri-apps/plugin-shell`'s `open()` calls underneath.
 *
 * Returns `false` instead of throwing: a folder that cannot be revealed is a
 * degraded state, not an error the moment deserves. The caller falls back to
 * showing the path itself, which is always available.
 */
import { invoke, isTauri } from '@tauri-apps/api/core';

export async function openPath(path: string): Promise<boolean> {
	if (!path || !isTauri()) return false;
	try {
		await invoke('plugin:shell|open', { path });
		return true;
	} catch (error) {
		console.warn('[Reveal] shell open failed:', error);
		return false;
	}
}
