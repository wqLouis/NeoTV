import { getUiScale } from '#lib/utils/ui-scale';

export interface PlacementOptions {
	/** Preferred anchor x, in viewport px (left edge when align='left', right edge when align='right'). */
	x: number;
	/** Preferred top edge (usually the trigger's bottom plus the gap). */
	y: number;
	/** Anchor for the flipped position (usually the trigger's top). */
	flipY?: number;
	/** Horizontal alignment relative to x. */
	align?: 'left' | 'right';
	/** Distance between the trigger and the popup. */
	gap?: number;
	margin?: number;
}

/**
 * Place a top-layer popup relative to its anchor, flipping above when it would
 * leave the viewport and clamping within margins. Uses layout size
 * (offsetWidth/Height) so entry animations never skew measurement.
 */
export function placePopup(
	el: HTMLElement,
	{ x, y, flipY, align = 'left', gap = 6, margin = 8 }: PlacementOptions
) {
	el.style.left = '0px';
	el.style.top = '0px';

	const width = el.offsetWidth;
	const height = el.offsetHeight;
	const scale = getUiScale();
	const viewportW = window.innerWidth / scale;
	const viewportH = window.innerHeight / scale;

	let left = x;
	if (align === 'right' && left + width > viewportW - margin) {
		left = x - width;
	}
	left = Math.min(Math.max(margin, left), Math.max(margin, viewportW - width - margin));

	const flipped = y + height > viewportH - margin && flipY !== undefined;
	const top = flipped ? flipY - height - gap : y;

	el.style.left = `${left}px`;
	el.style.top = `${Math.max(margin, Math.min(top, viewportH - height - margin))}px`;
	el.style.transformOrigin = `${flipped ? 'bottom' : 'top'} ${align}`;

	return { flipped };
}
