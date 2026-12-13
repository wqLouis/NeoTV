import { browser } from '$app/env';
import type { ApiSite } from '#lib/api/constants';
import { applyUiScale, clampUiScale, UI_SCALE_DEFAULT } from '#lib/utils/ui-scale';

export type EffectsProfile = 'auto' | 'on' | 'off';

/** How the picture fills the player: letterbox, crop, or stretch. */
export type FitMode = 'contain' | 'cover' | 'fill';

export interface Settings {
	selectedApis: string[];
	customApis: ApiSite[];
	yellowFilterEnabled: boolean;
	adFilteringEnabled: boolean;
	autoplayEnabled: boolean;
	autoplayNextEpisode: boolean;
	landscapeOnPlay: boolean;
	commentaryFilterEnabled: boolean;
	preloaderCacheSizeMB: number;
	preloaderWorkerCount: number;
	followSystemAccent: boolean;
	reduceEffects: EffectsProfile;
	useSystemDecorations: boolean;
	uiScale: number;
	/** Force the desktop sidebar on a touch device; off keeps the tablet rails. */
	desktopLayout: boolean;
	/** How the picture fills the player; one choice for every film. */
	fit: FitMode;
}

const DEFAULT_SETTINGS: Settings = {
	selectedApis: ['dyttzy', 'bfzy', 'ruyi', 'wujin', 'ffzy'],
	customApis: [],
	yellowFilterEnabled: true,
	adFilteringEnabled: true,
	autoplayEnabled: true,
	autoplayNextEpisode: true,
	landscapeOnPlay: true,
	commentaryFilterEnabled: true,
	preloaderCacheSizeMB: 512,
	preloaderWorkerCount: 6,
	followSystemAccent: false,
	reduceEffects: 'auto',
	useSystemDecorations: false,
	uiScale: UI_SCALE_DEFAULT,
	desktopLayout: false,
	fit: 'contain'
};

export const WEBKITGTK_LINUX =
	typeof navigator !== 'undefined' &&
	/AppleWebKit/.test(navigator.userAgent) &&
	!/Chrome|Chromium|Edg/.test(navigator.userAgent) &&
	/Linux/.test(navigator.userAgent);

/* Whether the viewer has made the call on the platform palette themselves.
   Android turns Material You on by default the first time it is detected; an
   explicit choice — the switch, an imported config, a reset — is remembered
   here so the default never overrides it. */
const PALETTE_CHOICE_KEY = 'paletteChoiceMade';

/** Keep `<html data-perf>` in sync with the stored choice. */
export function applyEffectsProfile(value: EffectsProfile) {
	if (typeof document === 'undefined') return;
	const lean = value === 'on' || (value === 'auto' && WEBKITGTK_LINUX);
	if (lean) document.documentElement.dataset.perf = 'low';
	else delete document.documentElement.dataset.perf;
}

function createSettingsStore() {
	const initial = loadSettings();
	let settings = $state<Settings>(initial);

	/* The inline app.html script applies this before paint; re-apply here so
	   an imported or reset value always reaches the document. */
	applyUiScale(initial.uiScale);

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
		/** True once the viewer chose for themselves, which stops the Android default. */
		get systemAccentChosen() {
			return !browser || localStorage.getItem(PALETTE_CHOICE_KEY) === '1';
		},
		get useSystemDecorations() {
			return settings.useSystemDecorations;
		},
		get uiScale() {
			return settings.uiScale;
		},
		get desktopLayout() {
			return settings.desktopLayout;
		},
		get fit() {
			return settings.fit;
		},
		setFit(value: FitMode) {
			settings.fit = value;
			save();
		},
		setDesktopLayout(enabled: boolean) {
			settings.desktopLayout = enabled;
			save();
		},
		setUiScale(value: number) {
			const next = clampUiScale(value);
			settings.uiScale = next;
			save();
			applyUiScale(next);
		},
		setUseSystemDecorations(enabled: boolean) {
			settings.useSystemDecorations = enabled;
			save();
		},
		setFollowSystemAccent(enabled: boolean, origin: 'user' | 'auto' = 'user') {
			settings.followSystemAccent = enabled;
			save();
			if (browser && origin === 'user') localStorage.setItem(PALETTE_CHOICE_KEY, '1');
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
		get landscapeOnPlay() {
			return settings.landscapeOnPlay;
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
		setLandscapeOnPlay(enabled: boolean) {
			settings.landscapeOnPlay = enabled;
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
					landscapeOnPlay: settings.landscapeOnPlay,
					commentaryFilterEnabled: settings.commentaryFilterEnabled,
					preloaderCacheSizeMB: settings.preloaderCacheSizeMB,
					preloaderWorkerCount: settings.preloaderWorkerCount,
					followSystemAccent: settings.followSystemAccent,
					reduceEffects: settings.reduceEffects,
					useSystemDecorations: settings.useSystemDecorations,
					uiScale: settings.uiScale,
					fit: settings.fit
				},
				null,
				2
			);
		},
		importConfig(jsonStr: string): boolean {
			try {
				const imported = JSON.parse(jsonStr);
				settings = { ...DEFAULT_SETTINGS, ...imported };
				settings.uiScale = clampUiScale(Number(settings.uiScale));
				save();
				applyUiScale(settings.uiScale);
				if (browser) localStorage.setItem(PALETTE_CHOICE_KEY, '1');
				return true;
			} catch {
				return false;
			}
		},
		reset() {
			settings = { ...DEFAULT_SETTINGS };
			save();
			applyUiScale(settings.uiScale);
			/* A reset is a deliberate choice too: it must not be undone by the
			   Android default on the next launch. */
			if (browser) localStorage.setItem(PALETTE_CHOICE_KEY, '1');
		}
	};
}

export const settingsStore = createSettingsStore();
