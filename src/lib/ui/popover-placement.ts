import { getUiScale } from '#lib/utils/ui-scale';

export interface PlacementOptions {
	/** Preferred left edge, in viewport px. */
	x: number;
	/** Preferred top edge (usually the trigger's bottom plus the gap). */
	y: number;
	/** Anchor for the flipped position (usually the trigger's top). */
	flipY?: number;
	/** Distance between the trigger and the popup. */
	gap?: number;
	margin?: number;
}

/**
 * Place a top-layer popup under its trigger, flipping above when it would leave
 * the viewport and clamping horizontally. Uses layout size (offsetWidth/Height)
 * so the entry animation's scale never skews the measurement.
 *
 * All coordinates are layout px: callers divide visual rects by `getUiScale()`.
 */
export function placePopup(
	el: HTMLElement,
	{ x, y, flipY, gap = 6, margin = 8 }: PlacementOptions
) {
	el.style.left = '0px';
	el.style.top = '0px';

	const width = el.offsetWidth;
	const height = el.offsetHeight;
	const scale = getUiScale();
	const viewportW = window.innerWidth / scale;
	const viewportH = window.innerHeight / scale;

	const flipped = y + height > viewportH - margin && flipY !== undefined;
	const top = flipped ? flipY - height - gap : y;
	const left = Math.min(Math.max(margin, x), Math.max(margin, viewportW - width - margin));

	el.style.left = `${left}px`;
	el.style.top = `${Math.max(margin, Math.min(top, viewportH - height - margin))}px`;
	el.style.transformOrigin = `${flipped ? 'bottom' : 'top'} left`;

	return { flipped };
}
