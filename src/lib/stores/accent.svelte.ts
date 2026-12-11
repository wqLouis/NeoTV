import { invoke, isTauri } from '@tauri-apps/api/core';
import { settingsStore } from '#lib/stores/settings.svelte';
import { themeStore } from '#lib/stores/theme.svelte';

/**
 * Optional platform accent. The product's own accent is projector amber; this
 * only takes over when the viewer asks for it in 设置 → 外观.
 */

function parseHex(hex: string): [number, number, number] | null {
	const value = hex.replace('#', '').trim();
	if (value.length !== 6) return null;
	const int = Number.parseInt(value, 16);
	if (Number.isNaN(int)) return null;
	return [(int >> 16) & 255, (int >> 8) & 255, int & 255];
}

function luminance([r, g, b]: [number, number, number]): number {
	const channel = (c: number) => {
		const s = c / 255;
		return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
	};
	return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

function mix([r, g, b]: [number, number, number], target: number, amount: number): string {
	const blend = (c: number) => Math.round(c + (target - c) * amount);
	return `#${[blend(r), blend(g), blend(b)].map((c) => c.toString(16).padStart(2, '0')).join('')}`;
}

const VARIABLES = [
	'--accent',
	'--accent-strong',
	'--accent-soft',
	'--accent-label',
	'--accent-text',
	'--selection'
] as const;

function createSystemAccentStore() {
	let color = $state<string | null>(null);
	let loaded = $state(false);
	let applied = $state(false);

	async function detect() {
		if (!isTauri()) {
			loaded = true;
			return;
		}
		try {
			const detected = await invoke<string | null>('system_accent_color');
			color = detected && /^#[0-9a-f]{6}$/i.test(detected) ? detected : null;
		} catch (error) {
			console.error('[Accent] Detection failed:', error);
			color = null;
		} finally {
			loaded = true;
		}
	}

	function clear() {
		if (!applied) return;
		const root = document.documentElement;
		for (const name of VARIABLES) root.style.removeProperty(name);
		applied = false;
	}

	function apply() {
		if (!color || !settingsStore.followSystemAccent) {
			clear();
			return;
		}
		const rgb = parseHex(color);
		if (!rgb) return;
		const [r, g, b] = rgb;
		const isDark = themeStore.resolved === 'dark';
		const dark = luminance(rgb) < 0.42;
		const root = document.documentElement;

		root.style.setProperty('--accent', color);
		root.style.setProperty('--accent-strong', mix(rgb, isDark ? 255 : 0, 0.18));
		root.style.setProperty('--accent-soft', `rgba(${r}, ${g}, ${b}, ${isDark ? 0.2 : 0.14})`);
		root.style.setProperty('--accent-label', dark ? '#ffffff' : '#180c00');
		/* As text it must clear 4.5:1 on both the canvas and its own tint. */
		root.style.setProperty(
			'--accent-text',
			isDark ? mix(rgb, 255, dark ? 0.35 : 0) : mix(rgb, 0, 0.32)
		);
		root.style.setProperty('--selection', `rgba(${r}, ${g}, ${b}, 0.3)`);
		applied = true;
	}

	return {
		get color() {
			return color;
		},
		get available() {
			return loaded && color !== null;
		},
		apply,
		async init() {
			await detect();
		}
	};
}

export const systemAccentStore = createSystemAccentStore();
