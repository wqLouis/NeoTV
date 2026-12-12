import { invoke, isTauri } from '@tauri-apps/api/core';

export interface FavouriteItem {
	id: string;
	title: string;
	source: string;
	cover?: string;
	episode?: string | null;
	episodeIndex?: number;
	addedAt: number;
}

interface RawFavouriteItem {
	id: string;
	title: string;
	source: string;
	cover?: string | null;
	episode?: string | null;
	episode_index?: number | null;
	added_at: number;
}

/** One favourite is `(id, source, episode)`; absent and `null` are the same
 *  entry, so a record written from one side matches a lookup from the other. */
function entryKey(item: { id: string; source: string; episode?: string | null }): string {
	return JSON.stringify([item.id, item.source, item.episode ?? null]);
}

function fromRaw(item: RawFavouriteItem): FavouriteItem {
	return {
		id: item.id,
		title: item.title,
		source: item.source,
		...(item.cover ? { cover: item.cover } : {}),
		episode: item.episode ?? null,
		...(typeof item.episode_index === 'number' ? { episodeIndex: item.episode_index } : {}),
		addedAt: item.added_at
	};
}

/** Keeps the first occurrence of every entry, so an old duplicate can never
 *  crash the keyed list on the library screen. */
function dedupe(items: FavouriteItem[]): FavouriteItem[] {
	const keys: string[] = [];
	const unique: FavouriteItem[] = [];
	for (const item of items) {
		const key = entryKey(item);
		if (keys.includes(key)) continue;
		keys.push(key);
		unique.push(item);
	}
	return unique;
}

function createFavouritesStore() {
	let favourites = $state<FavouriteItem[]>([]);
	let initialized = $state(false);

	async function loadFavourites() {
		try {
			if (!isTauri()) return;
			const items = await invoke<RawFavouriteItem[]>('favourites_get_all');
			// Convert snake_case from Rust to camelCase for frontend
			favourites = dedupe(items.map(fromRaw));
		} catch (e) {
			console.error('[Favourites] Failed to load from Rust:', e);
			favourites = [];
		}
		initialized = true;
	}

	// Initial load
	loadFavourites();

	return {
		get items() {
			return favourites;
		},
		get loaded() {
			return initialized;
		},
		async add(item: Omit<FavouriteItem, 'addedAt'>) {
			try {
				// Convert camelCase to snake_case for Rust
				const rustItem = {
					id: item.id,
					title: item.title,
					source: item.source,
					cover: item.cover ?? null,
					episode: item.episode ?? null,
					episode_index: item.episodeIndex ?? null,
					added_at: Date.now()
				};
				if (!isTauri()) return;
				await invoke('favourites_add', { item: rustItem });
				// Update local state — Rust ignores duplicates, so match it.
				const entry: FavouriteItem = {
					id: item.id,
					title: item.title,
					source: item.source,
					...(item.cover ? { cover: item.cover } : {}),
					episode: item.episode ?? null,
					...(typeof item.episodeIndex === 'number' ? { episodeIndex: item.episodeIndex } : {}),
					addedAt: rustItem.added_at
				};
				const key = entryKey(entry);
				if (favourites.some((existing) => entryKey(existing) === key)) return;
				favourites = dedupe([entry, ...favourites]);
			} catch (e) {
				console.error('[Favourites] Failed to add:', e);
			}
		},
		async remove(id: string, source: string, episode?: string | null) {
			try {
				if (!isTauri()) return;
				const key = entryKey({ id, source, episode });
				await invoke('favourites_remove', { id, source, episode: episode ?? null });
				favourites = favourites.filter((item) => entryKey(item) !== key);
			} catch (e) {
				console.error('[Favourites] Failed to remove:', e);
			}
		},
		has(id: string, source: string, episode?: string | null): boolean {
			const key = entryKey({ id, source, episode });
			return favourites.some((item) => entryKey(item) === key);
		},
		async clear() {
			try {
				if (!isTauri()) return;
				await invoke('favourites_clear');
				favourites = [];
			} catch (e) {
				console.error('[Favourites] Failed to clear:', e);
			}
		},
		async refresh() {
			await loadFavourites();
		}
	};
}

export const favouritesStore = createFavouritesStore();
