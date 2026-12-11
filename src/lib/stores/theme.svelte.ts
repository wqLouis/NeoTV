import { browser } from '$app/env';

export type Theme = 'light' | 'dark' | 'system';

function loadTheme(): Theme {
	if (!browser) return 'system';
	const stored = localStorage.getItem('theme');
	if (stored === 'light' || stored === 'dark' || stored === 'system') {
		return stored;
	}
	return 'system';
}

function prefersDark(): boolean {
	return browser && window.matchMedia('(prefers-color-scheme: dark)').matches;
}

function createThemeStore() {
	let theme = $state<Theme>(loadTheme());
	let dark = $state(browser ? prefersDark() : true);

	function applyTheme(value: Theme) {
		if (!browser) return;

		dark = value === 'dark' || (value === 'system' && prefersDark());
		document.documentElement.classList.toggle('dark', dark);

		// Keep <meta name="color-scheme"> in sync so native UI (scrollbars,
		// form controls, canvas) follows the override too.
		const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
		if (meta) {
			meta.content = value === 'system' ? 'light dark' : value;
		}
	}

	function save() {
		if (!browser) return;
		localStorage.setItem('theme', theme);
		applyTheme(theme);
	}

	return {
		get current() {
			return theme;
		},
		get resolved(): 'light' | 'dark' {
			return dark ? 'dark' : 'light';
		},
		setTheme(value: Theme) {
			theme = value;
			save();
		},
		init() {
			applyTheme(theme);

			if (!browser) return;
			window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
				if (theme === 'system') applyTheme('system');
			});
		}
	};
}

export const themeStore = createThemeStore();
