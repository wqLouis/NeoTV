/**
 * Predicts HLS episode download size without downloading media segments.
 *
 * Calls the Rust `estimate_hls_size` command (which probes one middle segment
 * via HEAD / 1-byte Range and scales by segment count, falling back to
 * BANDWIDTH or duration) and caches results per URL for instant line switches.
 */
import { invoke, isTauri } from '@tauri-apps/api/core';

const sizeCache: Record<string, number | null> = {};

export async function estimateHlsSize(
	url: string,
	headers?: Record<string, string>
): Promise<number | null> {
	if (!url || !isTauri()) return null;
	if (Object.hasOwn(sizeCache, url)) return sizeCache[url];

	try {
		const bytes = await invoke<number | null>('estimate_hls_size', {
			url,
			headers: headers && Object.keys(headers).length > 0 ? headers : undefined
		});
		const valid = typeof bytes === 'number' && Number.isFinite(bytes) && bytes > 0 ? bytes : null;
		sizeCache[url] = valid;
		return valid;
	} catch (cause) {
		console.debug('[Downloads] size estimate unavailable:', cause);
		sizeCache[url] = null;
		return null;
	}
}

/** Human-readable predicted file size, e.g. `约 428 MB` or `约 1.42 GB`. */
export function formatEstimatedSize(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes <= 0) return '';
	const mb = bytes / (1024 * 1024);
	if (mb < 1024) return `约 ${Math.max(1, Math.round(mb))} MB`;
	return `约 ${(mb / 1024).toFixed(2)} GB`;
}
