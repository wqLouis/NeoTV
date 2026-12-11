/**
 * UI scale (`zoom` on the document root).
 *
 * The app is laid out in absolute px in places, so a root font-size scale
 * would only stretch the rem-based spacing. Zooming the root scales text,
 * controls and materials together, as a platform display setting should.
 *
 * Viewport units are not adjusted by `zoom`, so the layout reads its usable
 * viewport from `--app-h` / `--app-w` (see layout.css). JS that positions
 * top-layer popovers from `getBoundingClientRect()` must convert the visual
 * coordinates back to layout px with `getUiScale()`.
 */
export const UI_SCALE_MIN = 0.85;
export const UI_SCALE_MAX = 1.35;
export const UI_SCALE_DEFAULT = 1;

export const UI_SCALE_OPTIONS: { value: number; label: string }[] = [
	{ value: 0.9, label: '90%' },
	{ value: 1, label: '100%' },
	{ value: 1.1, label: '110%' },
	{ value: 1.25, label: '125%' }
];

export function clampUiScale(value: number): number {
	if (!Number.isFinite(value)) return UI_SCALE_DEFAULT;
	return Math.min(UI_SCALE_MAX, Math.max(UI_SCALE_MIN, value));
}

/** Apply the scale before first paint (also mirrored inline in app.html). */
export function applyUiScale(value: number) {
	if (typeof document === 'undefined') return;
	const scale = clampUiScale(value);
	const root = document.documentElement;
	root.style.setProperty('--ui-scale', String(scale));
	/* Leave 100% alone: no zoom layer, no compositing change. */
	if (scale === 1) root.style.removeProperty('zoom');
	else root.style.setProperty('zoom', String(scale));
}

/** The visual → layout px factor for top-layer popover placement. */
export function getUiScale(): number {
	if (typeof document === 'undefined') return 1;
	const value = parseFloat(
		getComputedStyle(document.documentElement).getPropertyValue('--ui-scale')
	);
	return Number.isFinite(value) && value > 0 ? value : 1;
}
