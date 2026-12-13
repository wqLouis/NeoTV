import { browser } from '$app/env';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { settingsStore } from '#lib/stores/settings.svelte';
import { themeStore } from '#lib/stores/theme.svelte';
import {
	MATERIAL_TOKENS,
	accentOnlyTokens,
	materialTokens,
	parseMaterialScheme,
	type MaterialScheme
} from '#lib/utils/material-you';

/**
 * The platform's own colour scheme.
 *
 * On Android the host derives the full Material You role set from the wallpaper
 * palette (MainActivity.kt → `NeoTVAndroid.palette()`) and the app repaints its
 * window, surfaces, labels and accent with it; the switch in 设置 → 外观 turns
 * that on once and off for good if the viewer prefers the projector amber.
 *
 * macOS, Windows and GNOME only expose a highlight colour, so there the switch
 * stays accent-only — the same five tokens as before.
 *
 * Nothing is applied unless the switch is on: the app's own amber identity is
 * the default the rest of the design system is written against.
 */

interface AndroidHost {
	palette(): string;
}

function androidHost(): AndroidHost | null {
	if (typeof window === 'undefined') return null;
	const candidate = (window as unknown as { NeoTVAndroid?: Partial<AndroidHost> }).NeoTVAndroid;
	if (!candidate || typeof candidate.palette !== 'function') return null;
	return candidate as AndroidHost;
}

const HEX = /^#[0-9a-f]{6}$/i;

type Kind = 'material' | 'accent';

function createSystemPaletteStore() {
	let scheme = $state<MaterialScheme | null>(null);
	let highlight = $state<string | null>(null);
	let loaded = $state(false);
	let applied: Kind | null = null;

	async function detect() {
		const host = androidHost();
		if (host) {
			try {
				scheme = parseMaterialScheme(host.palette());
			} catch (error) {
				console.error('[Palette] Material You detection failed:', error);
			}
		}

		if (!scheme && isTauri()) {
			try {
				const detected = await invoke<string | null>('system_accent_color');
				highlight = detected && HEX.test(detected) ? detected : null;
			} catch (error) {
				console.error('[Palette] Accent detection failed:', error);
				highlight = null;
			}
		}

		loaded = true;
	}

	/** Ask the host again (the wallpaper may have changed while we were away). */
	function refresh() {
		const host = androidHost();
		if (!host) return;
		const next = parseMaterialScheme(host.palette());
		scheme = next ?? scheme;
	}

	function clear() {
		if (!applied) return;
		const root = document.documentElement;
		for (const name of MATERIAL_TOKENS) root.style.removeProperty(name);
		applied = null;
	}

	/* Everything is written as an inline custom property, which outranks both
	   `:root` and `.dark`; a mode switch therefore has to rewrite every token,
	   and dropping back to accent-only has to clear the extra ones first. */
	function write(tokens: Record<string, string>, kind: Kind) {
		if (applied && applied !== kind) clear();
		const root = document.documentElement;
		for (const [name, value] of Object.entries(tokens)) root.style.setProperty(name, value);
		applied = kind;
	}

	function apply() {
		if (!settingsStore.followSystemAccent) {
			clear();
			return;
		}

		const mode = themeStore.resolved;
		if (scheme) {
			write(materialTokens(scheme[mode], mode), 'material');
			return;
		}

		if (highlight) {
			const tokens = accentOnlyTokens(highlight, mode);
			if (Object.keys(tokens).length === 0) {
				clear();
				return;
			}
			write(tokens, 'accent');
			return;
		}

		clear();
	}

	/*
	 * The palette owns its own update, instead of being called from a page
	 * effect: the surfaces it writes are global, and a scheme that arrives after
	 * mount (the host answers asynchronously) or a theme switch made from a
	 * sheet must repaint even on a surface that never mounted the layout again.
	 * An effect root keeps that subscription alive for the life of the app.
	 */
	if (browser) {
		$effect.root(() => {
			$effect(() => {
				void settingsStore.followSystemAccent;
				void themeStore.resolved;
				void scheme;
				void highlight;
				apply();
			});
		});
	}

	return {
		/** Something the platform can hand over — a scheme or an accent. */
		get available() {
			return loaded && (scheme !== null || highlight !== null);
		},
		/** A whole Material You scheme, not just a highlight. */
		get full() {
			return scheme !== null;
		},
		/** The current accent, for the settings swatches. */
		get accent(): string | null {
			return scheme ? scheme[themeStore.resolved].primary : highlight;
		},
		/** Accent, secondary and tertiary of the active mode. */
		get swatches(): string[] {
			if (!scheme) return highlight ? [highlight] : [];
			const roles = scheme[themeStore.resolved];
			/* A monochrome wallpaper collapses the three into one dot. */
			return [...new Set([roles.primary, roles.secondary, roles.tertiary])];
		},
		apply,
		async init() {
			await detect();
			/* A phone that ships Material You should look like a phone that ships
			   Material You: adopt the wallpaper palette unless the viewer has
			   already made the call in 设置 → 外观. */
			if (!scheme) return;
			if (!settingsStore.systemAccentChosen) {
				settingsStore.setFollowSystemAccent(true, 'auto');
			}
			/* A new wallpaper recolours the phone without restarting the app; the
			   host hands back the cached scheme until the seed actually changes. */
			document.addEventListener('visibilitychange', () => {
				if (document.visibilityState === 'visible') refresh();
			});
		}
	};
}

export const systemPaletteStore = createSystemPaletteStore();
