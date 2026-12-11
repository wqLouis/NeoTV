import { browser } from '$app/env';
import type { ApiSite } from '#lib/api/constants';

export type EffectsProfile = 'auto' | 'on' | 'off';

export interface Settings {
	selectedApis: string[];
	customApis: ApiSite[];
	yellowFilterEnabled: boolean;
	adFilteringEnabled: boolean;
	autoplayEnabled: boolean;
	autoplayNextEpisode: boolean;
	commentaryFilterEnabled: boolean;
	preloaderCacheSizeMB: number;
	preloaderWorkerCount: number;
	followSystemAccent: boolean;
	reduceEffects: EffectsProfile;
	useSystemDecorations: boolean;
}

const DEFAULT_SETTINGS: Settings = {
	selectedApis: ['dyttzy', 'bfzy', 'ruyi', 'wujin', 'ffzy'],
	customApis: [],
	yellowFilterEnabled: true,
	adFilteringEnabled: true,
	autoplayEnabled: true,
	autoplayNextEpisode: true,
	commentaryFilterEnabled: true,
	preloaderCacheSizeMB: 512,
	preloaderWorkerCount: 6,
	followSystemAccent: false,
	reduceEffects: 'auto',
	useSystemDecorations: false
};

export const WEBKITGTK_LINUX =
	typeof navigator !== 'undefined' &&
	/AppleWebKit/.test(navigator.userAgent) &&
	!/Chrome|Chromium|Edg/.test(navigator.userAgent) &&
	/Linux/.test(navigator.userAgent);

/** Keep `<html data-perf>` in sync with the stored choice. */
export function applyEffectsProfile(value: EffectsProfile) {
	if (typeof document === 'undefined') return;
	const lean = value === 'on' || (value === 'auto' && WEBKITGTK_LINUX);
	if (lean) document.documentElement.dataset.perf = 'low';
	else delete document.documentElement.dataset.perf;
}

function createSettingsStore() {
	let settings = $state<Settings>(loadSettings());

	function loadSettings(): Settings {
		if (!browser) return DEFAULT_SETTINGS;
		const stored = localStorage.getItem('appSettings');
		if (!stored) return DEFAULT_SETTINGS;
		try {
			return { ...DEFAULT_SETTINGS, ...JSON.parse(stored) };
		} catch {
			return DEFAULT_SETTINGS;
		}
	}

	function save() {
		if (browser) {
			localStorage.setItem('appSettings', JSON.stringify(settings));
		}
	}

	return {
		get reduceEffects() {
			return settings.reduceEffects;
		},
		setReduceEffects(value: EffectsProfile) {
			settings.reduceEffects = value;
			save();
			applyEffectsProfile(value);
		},
		get followSystemAccent() {
			return settings.followSystemAccent;
		},
		get useSystemDecorations() {
			return settings.useSystemDecorations;
		},
		setUseSystemDecorations(enabled: boolean) {
			settings.useSystemDecorations = enabled;
			save();
		},
		setFollowSystemAccent(enabled: boolean) {
			settings.followSystemAccent = enabled;
			save();
		},
		get selectedApis() {
			return settings.selectedApis;
		},
		get customApis() {
			return settings.customApis;
		},
		get yellowFilterEnabled() {
			return settings.yellowFilterEnabled;
		},
		get adFilteringEnabled() {
			return settings.adFilteringEnabled;
		},
		get autoplayEnabled() {
			return settings.autoplayEnabled;
		},
		get autoplayNextEpisode() {
			return settings.autoplayNextEpisode;
		},
		get commentaryFilterEnabled() {
			return settings.commentaryFilterEnabled;
		},
		get preloaderCacheSizeMB() {
			return settings.preloaderCacheSizeMB;
		},
		get preloaderWorkerCount() {
			return settings.preloaderWorkerCount;
		},
		setSelectedApis(apis: string[]) {
			settings.selectedApis = apis;
			save();
		},
		toggleApi(apiKey: string) {
			const idx = settings.selectedApis.indexOf(apiKey);
			if (idx >= 0) {
				settings.selectedApis = settings.selectedApis.filter((k) => k !== apiKey);
			} else {
				settings.selectedApis = [...settings.selectedApis, apiKey];
			}
			save();
		},
		addCustomApi(api: ApiSite) {
			settings.customApis = [...settings.customApis, api];
			save();
		},
		removeCustomApi(index: number) {
			settings.customApis = settings.customApis.filter((_, i) => i !== index);
			save();
		},
		setYellowFilterEnabled(enabled: boolean) {
			settings.yellowFilterEnabled = enabled;
			save();
		},
		setAdFilteringEnabled(enabled: boolean) {
			settings.adFilteringEnabled = enabled;
			save();
		},
		setCommentaryFilterEnabled(enabled: boolean) {
			settings.commentaryFilterEnabled = enabled;
			save();
		},
		setAutoplayEnabled(enabled: boolean) {
			settings.autoplayEnabled = enabled;
			save();
		},
		setAutoplayNextEpisode(enabled: boolean) {
			settings.autoplayNextEpisode = enabled;
			save();
		},
		setPreloaderCacheSizeMB(size: number) {
			settings.preloaderCacheSizeMB = size;
			save();
		},
		setPreloaderWorkerCount(count: number) {
			settings.preloaderWorkerCount = count;
			save();
		},
		exportConfig(): string {
			return JSON.stringify(
				{
					selectedApis: settings.selectedApis,
					customApis: settings.customApis,
					yellowFilterEnabled: settings.yellowFilterEnabled,
					adFilteringEnabled: settings.adFilteringEnabled,
					autoplayEnabled: settings.autoplayEnabled,
					autoplayNextEpisode: settings.autoplayNextEpisode,
					commentaryFilterEnabled: settings.commentaryFilterEnabled,
					preloaderCacheSizeMB: settings.preloaderCacheSizeMB,
					preloaderWorkerCount: settings.preloaderWorkerCount,
					followSystemAccent: settings.followSystemAccent,
					reduceEffects: settings.reduceEffects,
					useSystemDecorations: settings.useSystemDecorations
				},
				null,
				2
			);
		},
		importConfig(jsonStr: string): boolean {
			try {
				const imported = JSON.parse(jsonStr);
				settings = { ...DEFAULT_SETTINGS, ...imported };
				save();
				return true;
			} catch {
				return false;
			}
		},
		reset() {
			settings = { ...DEFAULT_SETTINGS };
			save();
		}
	};
}

export const settingsStore = createSettingsStore();
