/**
 * Shared-element transitions: the source panel becomes the film.
 *
 * The View Transitions API snapshots named elements, so a panel and the surface
 * it turns into are one element across the cut: the panel expands, the poster
 * takes the frame, the title settles into the curtain. Everything unnamed stays
 * live, which is what keeps the video and the transport running underneath.
 *
 * `html { view-transition-name: none }` in layout.css keeps the root out of the
 * snapshot, so a transition costs one image per named element, not a full-page
 * screenshot — and the app's own chrome is never taken out of the live tree.
 */
import { tick } from 'svelte';

let running = false;

/** True while a shared-element transition owns the snapshot. */
export function morphing() {
	return running;
}

/** Whether this runtime can morph at all. */
export function canMorph(): boolean {
	if (typeof document === 'undefined') return false;
	if (typeof document.startViewTransition !== 'function') return false;
	if (matchMedia('(prefers-reduced-motion: reduce)').matches) return false;
	return document.documentElement.dataset.perf !== 'low';
}

/**
 * Run `change` as a shared-element transition.
 *
 * `change` must leave the DOM in its final shape before it resolves: await the
 * navigation, or `tick()`, inside it. Without the API (older WebKitGTK, reduced
 * motion, the lean profile) the change still happens — it just cuts.
 */
export async function morph(change: () => void | Promise<void>): Promise<void> {
	if (!canMorph() || running) {
		await change();
		return;
	}
	running = true;
	try {
		const transition = document.startViewTransition(async () => {
			await change();
			await tick();
		});
		await transition.finished;
	} catch {
		/* The transition itself failed (refused, or interrupted by another
		   navigation). That must not swallow the change the user asked for — and
		   running it twice is safe, because every caller assigns, it does not
		   accumulate. */
		await change();
	} finally {
		running = false;
	}
}

/**
 * The names a player hands to the panel it grew out of. A component that owns
 * an element registers it here instead of hard-coding a style, so two surfaces
 * can never claim the same name at once.
 */
export const MORPH = {
	surface: 'player-surface',
	poster: 'player-poster',
	title: 'player-title',
	play: 'player-play',
	rail: 'player-rail'
} as const;
