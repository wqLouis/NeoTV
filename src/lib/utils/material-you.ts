/**
 * Material You → NeoTV tokens.
 *
 * The Android host (MainActivity.kt) derives the platform's dynamic colour
 * scheme from the wallpaper palette and hands the page a role set in both
 * modes: `primary`, `onPrimary`, `surface`, the surface container ladder,
 * `onSurface`, `outline`, `error`… This module turns those roles into the CSS
 * custom properties layout.css defines, so the app's window, cards, labels,
 * hairlines and accent all come from the phone instead of a hard-coded amber.
 *
 * The mapping is deliberately not a straight Material 3 translation:
 *
 * - Only colours come from the scheme. Hierarchy, translucency, shadow and the
 *   label ramp keep the product's own grammar, so a Material You phone looks
 *   like NeoTV tinted by the wallpaper rather than an app wearing another
 *   app's clothes.
 * - Light puts the window on `surfaceContainerHigh` and the cards on
 *   `surfaceContainerLowest` (the app's light mode is a grey window with white
 *   cards); dark lifts each step from `surface`. Both directions are read off
 *   the same ladder, so the tones — and their tint — are still the wallpaper's.
 */

export type MaterialRole =
	| 'primary'
	| 'onPrimary'
	| 'primaryContainer'
	| 'onPrimaryContainer'
	| 'secondary'
	| 'secondaryContainer'
	| 'onSecondaryContainer'
	| 'tertiary'
	| 'tertiaryContainer'
	| 'error'
	| 'onError'
	| 'surface'
	| 'surfaceContainerLowest'
	| 'surfaceContainerLow'
	| 'surfaceContainer'
	| 'surfaceContainerHigh'
	| 'surfaceContainerHighest'
	| 'onSurface'
	| 'onSurfaceVariant'
	| 'surfaceVariant'
	| 'outline'
	| 'outlineVariant'
	| 'inverseSurface'
	| 'inverseOnSurface'
	| 'scrim';

export type MaterialRoles = Record<MaterialRole, string>;

export interface MaterialScheme {
	seed: string;
	light: MaterialRoles;
	dark: MaterialRoles;
}

export type ThemeMode = 'light' | 'dark';

/** Every property a platform palette replaces; cleared together when it is
 *  switched off. (The accent-only set is a subset.) */
export const MATERIAL_TOKENS = [
	'--bg',
	'--bg-translucent',
	'--sidebar',
	'--bg-elev',
	'--bg-elev-2',
	'--bg-elev-3',
	'--bg-scrim',
	'--menu-bg',
	'--glass',
	'--glass-strong',
	'--glass-line',
	'--seg-thumb',
	'--label',
	'--label-2',
	'--label-3',
	'--label-4',
	'--sep',
	'--sep-strong',
	'--fill',
	'--fill-2',
	'--fill-3',
	'--scrollbar',
	'--scrollbar-hover',
	'--bad',
	'--accent',
	'--accent-strong',
	'--accent-soft',
	'--accent-label',
	'--accent-text',
	'--selection'
] as const;

const ROLES: readonly MaterialRole[] = [
	'primary',
	'onPrimary',
	'primaryContainer',
	'onPrimaryContainer',
	'secondary',
	'secondaryContainer',
	'onSecondaryContainer',
	'tertiary',
	'tertiaryContainer',
	'error',
	'onError',
	'surface',
	'surfaceContainerLowest',
	'surfaceContainerLow',
	'surfaceContainer',
	'surfaceContainerHigh',
	'surfaceContainerHighest',
	'onSurface',
	'onSurfaceVariant',
	'surfaceVariant',
	'outline',
	'outlineVariant',
	'inverseSurface',
	'inverseOnSurface',
	'scrim'
];

const HEX = /^#[0-9a-f]{6}$/i;

type Rgb = [number, number, number];

function parseHex(hex: string): Rgb | null {
	if (!HEX.test(hex)) return null;
	const value = Number.parseInt(hex.slice(1), 16);
	return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

function toHex([r, g, b]: Rgb): string {
	const channel = (value: number) => Math.round(Math.min(255, Math.max(0, value)));
	return `#${[channel(r), channel(g), channel(b)]
		.map((value) => value.toString(16).padStart(2, '0'))
		.join('')}`;
}

/** `#rrggbb` at an opacity, for the translucent materials the chrome uses. */
function alpha(hex: string, opacity: number): string {
	const rgb = parseHex(hex);
	if (!rgb) return hex;
	return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${opacity})`;
}

/** Blend two colours in sRGB; used only to nudge a tone, never to invent one. */
function mix(hex: string, target: string, amount: number): string {
	const from = parseHex(hex);
	const to = parseHex(target);
	if (!from || !to) return hex;
	return toHex([
		from[0] + (to[0] - from[0]) * amount,
		from[1] + (to[1] - from[1]) * amount,
		from[2] + (to[2] - from[2]) * amount
	]);
}

function luminance([r, g, b]: Rgb): number {
	const channel = (value: number) => {
		const scaled = value / 255;
		return scaled <= 0.03928 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
	};
	return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

function contrast(a: Rgb, b: Rgb): number {
	const first = luminance(a);
	const second = luminance(b);
	const lighter = Math.max(first, second);
	const darker = Math.min(first, second);
	return (lighter + 0.05) / (darker + 0.05);
}

/**
 * Accent as text: a filled accent works as a surface, but as a label it has to
 * clear 4.5:1 on the canvas *and* on its own tint. Material's tones already do
 * on their own surfaces; the loop only defends against a wallpaper whose
 * primary lands just short once the app's translucency is applied.
 */
function readable(hex: string, backgrounds: string[], dark: boolean): string {
	const parseBackgrounds = () =>
		backgrounds.map(parseHex).filter((rgb): rgb is Rgb => rgb !== null);
	const parsed = parseHex(hex);
	if (!parsed) return hex;
	let current: Rgb = parsed;
	const target = dark ? '#ffffff' : '#000000';
	for (let step = 0; step < 12; step += 1) {
		if (parseBackgrounds().every((bg) => contrast(current, bg) >= 4.5)) break;
		current = parseHex(mix(toHex(current), target, 0.08)) ?? current;
	}
	return toHex(current);
}

/** The accent family, shared by the full scheme and the accent-only platforms. */
function accentTokens(primary: string, onPrimary: string, canvas: string, dark: boolean) {
	const soft = dark ? 0.16 : 0.14;
	const tinted = mix(canvas, primary, soft);
	return {
		'--accent': primary,
		'--accent-strong': mix(primary, dark ? '#ffffff' : '#000000', 0.18),
		'--accent-soft': alpha(primary, soft),
		'--accent-label': onPrimary,
		'--accent-text': readable(primary, [canvas, tinted], dark),
		'--selection': alpha(primary, dark ? 0.3 : 0.26)
	};
}

/**
 * Parse the host's palette JSON. Anything malformed — a truncated string, a
 * role the page does not know, a colour that is not `#rrggbb` — yields null so
 * the store falls back to the accent-only path instead of half-applying.
 */
export function parseMaterialScheme(json: string): MaterialScheme | null {
	if (!json) return null;
	let raw: unknown;
	try {
		raw = JSON.parse(json);
	} catch {
		return null;
	}
	if (typeof raw !== 'object' || raw === null) return null;

	const scheme = raw as { seed?: unknown; light?: unknown; dark?: unknown };
	if (typeof scheme.seed !== 'string' || !HEX.test(scheme.seed)) return null;

	const read = (mode: unknown): MaterialRoles | null => {
		if (typeof mode !== 'object' || mode === null) return null;
		const source = mode as Record<string, unknown>;
		const roles = {} as MaterialRoles;
		for (const role of ROLES) {
			const value = source[role];
			if (typeof value !== 'string' || !HEX.test(value)) return null;
			roles[role] = value;
		}
		return roles;
	};

	const light = read(scheme.light);
	const dark = read(scheme.dark);
	if (!light || !dark) return null;
	return { seed: scheme.seed, light, dark };
}

/**
 * The full token map for one mode. Every property in MATERIAL_TOKENS is always
 * present: these are written as inline custom properties, which outrank both
 * `:root` and `.dark`, so a partial map would leak the previous mode's colours
 * through the gap.
 */
export function materialTokens(roles: MaterialRoles, mode: ThemeMode): Record<string, string> {
	const dark = mode === 'dark';
	const role = (name: MaterialRole) => roles[name];

	const surface = role('surface');
	const onSurface = role('onSurface');
	const primary = role('primary');

	/*
	 * Material's own neutrals are almost grey — the wallpaper lives in the
	 * *containers* (`primaryContainer`, `secondaryContainer`), not in `surface`.
	 * A straight M3 translation therefore looks like a white app with a coloured
	 * accent, which is not what “from the wallpaper” means to someone who just
	 * turned it on. So the ladder keeps its tones and the *chrome* is mixed with
	 * the scheme's own secondary container: the tab bar, toolbar, menus and
	 * fills carry the wallpaper's hue while the window stays a quiet grey and
	 * the cards stay white.
	 */
	const chromeBase = dark ? role('surfaceContainer') : role('surfaceContainerLow');
	const chrome = mix(chromeBase, role('secondaryContainer'), dark ? 0.18 : 0.42);
	const chromeHigh = dark ? role('surfaceContainerHigh') : role('surfaceContainerLowest');
	/* Ink pulled a little towards the wallpaper, so hairlines and hover fills
	   belong to the palette instead of sitting on top of it. */
	const ink = mix(onSurface, primary, dark ? 0.35 : 0.45);

	/* Light: grey window, white cards. Dark: dark window, each step lifted. */
	const window = dark ? surface : role('surfaceContainerHigh');
	const card = dark ? role('surfaceContainer') : role('surfaceContainerLowest');

	return {
		'--bg': window,
		'--bg-translucent': alpha(window, dark ? 0.78 : 0.8),
		'--sidebar': role('surfaceContainerLow'),
		'--bg-elev': card,
		'--bg-elev-2': dark ? role('surfaceContainerHigh') : role('surfaceContainer'),
		'--bg-elev-3': role('surfaceContainerHighest'),
		'--bg-scrim': alpha(window, dark ? 0.4 : 0.5),
		/* Floating surfaces: one step above the cards, tinted like the chrome. */
		'--menu-bg': alpha(mix(chromeHigh, role('secondaryContainer'), dark ? 0.16 : 0.3), 0.94),
		'--glass': alpha(chrome, dark ? 0.74 : 0.8),
		'--glass-strong': alpha(mix(chromeHigh, chrome, dark ? 0.5 : 0.55), dark ? 0.88 : 0.9),
		'--glass-line': alpha(onSurface, dark ? 0.1 : 0.08),
		'--seg-thumb': dark ? alpha(onSurface, 0.22) : card,

		/* The label ramp keeps the app's four steps; only the ink is the scheme's. */
		'--label': onSurface,
		'--label-2': alpha(onSurface, dark ? 0.72 : 0.78),
		'--label-3': alpha(onSurface, dark ? 0.55 : 0.66),
		'--label-4': alpha(onSurface, dark ? 0.2 : 0.22),

		'--sep': alpha(ink, dark ? 0.09 : 0.1),
		'--sep-strong': alpha(ink, 0.16),
		'--fill': alpha(ink, dark ? 0.07 : 0.1),
		'--fill-2': alpha(ink, dark ? 0.11 : 0.16),
		'--fill-3': alpha(ink, dark ? 0.18 : 0.24),
		'--scrollbar': alpha(ink, dark ? 0.2 : 0.22),
		'--scrollbar-hover': alpha(ink, dark ? 0.34 : 0.38),

		/* Failure keeps being red, just the wallpaper's red. */
		'--bad': role('error'),

		...accentTokens(primary, role('onPrimary'), window, dark)
	};
}

/** Accent-only map for the platforms that expose just a highlight colour. */
export function accentOnlyTokens(hex: string, mode: ThemeMode): Record<string, string> {
	const dark = mode === 'dark';
	const rgb = parseHex(hex);
	if (!rgb) return {};
	const isDark = luminance(rgb) < 0.42;
	/* The canvas the accent will sit on: layout.css's own `--bg`, unchanged on
	   the platforms that only hand over a highlight colour. */
	const canvas = dark ? '#141416' : '#e9e9ec';
	return {
		...accentTokens(hex, isDark ? '#ffffff' : '#180c00', canvas, dark)
	};
}
