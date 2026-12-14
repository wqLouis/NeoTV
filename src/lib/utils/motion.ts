/**
 * Motion that answers to the viewer's setting.
 *
 * Svelte transitions animate regardless of `prefers-reduced-motion`; the CSS
 * ladder in layout.css only covers CSS transitions. Anything driven from script
 * asks here first, so a fold opens instantly when motion is reduced instead of
 * being the one thing on screen that still slides.
 */
import { cubicOut } from 'svelte/easing';

export function prefersReducedMotion(): boolean {
	if (typeof window === 'undefined') return true;
	return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

export function motionDuration(ms: number): number {
	return prefersReducedMotion() ? 0 : ms;
}

/** Shared parameters for an in-place disclosure (a folded list, a 简介). A
 *  factory, not a constant: the viewer's setting is read when it runs. */
export function disclosure(): { duration: number; easing: typeof cubicOut; opacity: number } {
	return { duration: motionDuration(300), easing: cubicOut, opacity: 0.4 };
}
