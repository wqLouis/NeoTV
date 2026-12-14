import { invoke, isTauri } from '@tauri-apps/api/core';

export interface HistoryItem {
	id: string;
	title: string;
	source: string;
	cover?: string;
	episode?: string | null;
	episodeIndex?: number;
	/** 番剧 only: the rule the episode was opened with, and its page URL. Old
	 *  records predate them, so both are optional and absent means "no way back
	 *  to the exact episode". */
	ruleId?: string;
	episodeUrl?: string;
	/** Playback progress in seconds. */
	position?: number;
	/** Total episode duration in seconds. */
	duration?: number;
}

/** Wire shape from Rust: absent optional fields arrive as `null`, and older
 *  builds spell `episodeIndex` in snake_case. */
interface RawHistoryItem {
	id: string;
	title: string;
	source: string;
	cover?: string | null;
	episode?: string | null;
	episode_index?: number | null;
	episodeIndex?: number | null;
	ruleId?: string | null;
	episodeUrl?: string | null;
	position?: number | null;
	duration?: number | null;
}

/** Maximum number of entries kept, matching the Rust store. */
const HISTORY_LIMIT = 100;

/**
 * One entry is `(id, source, episode)`. An absent episode and `null` are the
 * same entry — the player records a whole-title item with `undefined`, Rust
 * round-trips it as `null`. Treating those as different entries produced two
 * rows with the same keyed-`#each` key, which Svelte rejects at runtime and
 * SvelteKit surfaced as a 500 page on the library screen.
 */
function entryKey(item: { id: string; source: string; episode?: string | null }): string {
	return JSON.stringify([item.id, item.source, item.episode ?? null]);
}

function normalize(item: HistoryItem): HistoryItem {
	return {
		id: item.id,
		title: item.title,
		source: item.source,
		...(item.cover ? { cover: item.cover } : {}),
		episode: item.episode ?? null,
		...(typeof item.episodeIndex === 'number' ? { episodeIndex: item.episodeIndex } : {}),
		...(item.ruleId ? { ruleId: item.ruleId } : {}),
		...(item.episodeUrl ? { episodeUrl: item.episodeUrl } : {}),
		...(typeof item.position === 'number' && Number.isFinite(item.position) && item.position > 0
			? { position: Math.floor(item.position) }
			: {}),
		...(typeof item.duration === 'number' && Number.isFinite(item.duration) && item.duration > 0
			? { duration: Math.floor(item.duration) }
			: {})
	};
}

function fromRaw(item: RawHistoryItem): HistoryItem {
	return normalize({
		id: item.id,
		title: item.title,
		source: item.source,
		cover: item.cover ?? undefined,
		episode: item.episode ?? null,
		episodeIndex: item.episodeIndex ?? item.episode_index ?? undefined,
		ruleId: item.ruleId ?? undefined,
		episodeUrl: item.episodeUrl ?? undefined,
		position: item.position ?? undefined,
		duration: item.duration ?? undefined
	});
}

/** Keep the first occurrence of every entry, so an old duplicate on disk can
 *  never crash the keyed list again. */
function dedupe(items: HistoryItem[]): HistoryItem[] {
	const keys: string[] = [];
	const unique: HistoryItem[] = [];
	for (const item of items) {
		const key = entryKey(item);
		if (keys.includes(key)) continue;
		keys.push(key);
		unique.push(item);
	}
	return unique;
}

function createHistoryStore() {
	let history = $state<HistoryItem[]>([]);
	let initialized = $state(false);

	async function loadHistory() {
		try {
			if (!isTauri()) return;
			const items = await invoke<RawHistoryItem[]>('history_get_all');
			history = dedupe(items.map(fromRaw)).slice(0, HISTORY_LIMIT);
		} catch (e) {
			console.error('[History] Failed to load from Rust:', e);
			history = [];
		}
		initialized = true;
	}

	loadHistory();

	return {
		get items() {
			return history;
		},
		get loaded() {
			return initialized;
		},
		async add(item: HistoryItem) {
			try {
				if (!isTauri()) return;
				const entry = normalize(item);
				await invoke('history_add', { item: entry });
				const key = entryKey(entry);
				history = dedupe([
					entry,
					...history.filter((existing) => entryKey(existing) !== key)
				]).slice(0, HISTORY_LIMIT);
			} catch (e) {
				console.error('[History] Failed to add:', e);
			}
		},
		async remove(id: string, source: string, episode?: string | null) {
			try {
				if (!isTauri()) return;
				const key = entryKey({ id, source, episode });
				await invoke('history_remove', { id, source, episode: episode ?? null });
				history = history.filter((item) => entryKey(item) !== key);
			} catch (e) {
				console.error('[History] Failed to remove:', e);
			}
		},
		async clear() {
			try {
				if (!isTauri()) return;
				await invoke('history_clear');
				history = [];
			} catch (e) {
				console.error('[History] Failed to clear:', e);
			}
		},
		async refresh() {
			await loadHistory();
		}
	};
}

export const historyStore = createHistoryStore();

/** Formats seconds as `MM:SS` or `H:MM:SS` for history & resume labels. */
export function formatPlaybackTime(seconds: number): string {
	const total = Math.max(0, Math.floor(seconds));
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const s = total % 60;
	const pad = (n: number) => String(n).padStart(2, '0');
	return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

/** 0–100 progress percentage, or null when duration is unknown. */
export function playbackPercent(item: Pick<HistoryItem, 'position' | 'duration'>): number | null {
	if (!item.position || !item.duration || item.duration <= 0) return null;
	return Math.min(100, Math.max(0, Math.round((item.position / item.duration) * 100)));
}
