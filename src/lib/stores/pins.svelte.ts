import { browser } from '$app/env';
import { invoke, isTauri } from '@tauri-apps/api/core';

export interface PinnedFilter {
	id: string;
	label: string;
	/** Serialized `/browse` query, so a pin is just a link. */
	query: string;
}

const STORAGE_KEY = 'pinnedFilters';

/**
 * Sidebar pins belong with history and favourites: they are user data, so they
 * live in the app data directory (one `pins.json`) instead of webview storage,
 * which an update — or clearing site data — can wipe. The browser preview keeps
 * a localStorage mirror so the feature stays inspectable outside Tauri.
 */
function readLocal(): PinnedFilter[] {
	if (!browser) return [];
	try {
		const direct = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
		if (Array.isArray(direct)) return direct as PinnedFilter[];
		/* One-time migration from the settings blob written by older builds. */
		const legacy = JSON.parse(localStorage.getItem('appSettings') ?? 'null')?.pinnedFilters;
		return Array.isArray(legacy) ? (legacy as PinnedFilter[]) : [];
	} catch {
		return [];
	}
}

function isPin(value: unknown): value is PinnedFilter {
	const pin = value as PinnedFilter | null;
	return Boolean(pin?.id && pin.label && typeof pin.query === 'string');
}

function createPinsStore() {
	let items = $state<PinnedFilter[]>([]);
	let started = false;

	async function persist() {
		if (isTauri()) {
			try {
				await invoke('pins_save', { items });
				return;
			} catch (error) {
				console.error('[Pins] Failed to save:', error);
			}
		}
		if (browser) localStorage.setItem(STORAGE_KEY, JSON.stringify(items));
	}

	return {
		get items() {
			return items;
		},
		/** Load once; safe to call from every mount. */
		async init() {
			if (started) return;
			started = true;
			if (isTauri()) {
				try {
					const stored = (await invoke<PinnedFilter[]>('pins_load')).filter(isPin);
					if (stored.length > 0) {
						items = stored;
						localStorage.removeItem(STORAGE_KEY);
						return;
					}
				} catch (error) {
					console.error('[Pins] Failed to load:', error);
				}
			}
			items = readLocal().filter(isPin);
			if (items.length > 0) await persist();
		},
		async add(pin: { label: string; query: string }) {
			if (items.some((entry) => entry.query === pin.query)) return;
			items = [...items, { id: `${Date.now()}-${items.length}`, ...pin }];
			await persist();
		},
		async remove(id: string) {
			items = items.filter((entry) => entry.id !== id);
			await persist();
		}
	};
}

export const pinsStore = createPinsStore();
