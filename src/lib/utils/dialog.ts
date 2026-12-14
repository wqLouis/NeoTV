/**
 * Open/close motion for native modal sheets.
 *
 * Web Animations instead of CSS transitions on `display`: WebKitGTK does not
 * support `transition-behavior: allow-discrete` for top-layer elements, so a
 * CSS-only exit snaps there. This runs the exit first, then closes.
 */
import { raiseToastLayer } from './toast-layer';

const ENTER = 'cubic-bezier(0.16, 1, 0.3, 1)';
/* Apple's sheet curve: still quick off the mark, but it keeps a real tail
   instead of covering 90% of the distance in the first tenth of the time. */
const SHEET = 'cubic-bezier(0.32, 0.72, 0, 1)';
const EXIT = 'cubic-bezier(0.4, 0, 1, 1)';

/*
 * The backdrop fade runs longer than a hover state on purpose: 220ms on an
 * expo-out curve is 90% done in the first tenth of its time, which reads as the
 * screen simply going dark. A quarter of a second on the sheet curve is slow
 * enough to see.
 */
const SCRIM_FADE = 280;
/*
 * The same fade, shorter, for `prefers-reduced-motion`. A wash is not motion —
 * nothing travels — so it stays; only the panel's slide and pop are dropped.
 * Without this the backdrop snapped to full black the instant a dialog opened,
 * which reads as the screen flickering rather than as a deliberate dialog.
 */
const SCRIM_FADE_REDUCED = 180;
/* A wash, not a slide: the scrim takes the ordinary curve so the darkening is
   spread across its whole duration instead of arriving in the first frames. */
const WASH = 'cubic-bezier(0.4, 0, 0.2, 1)';

function prefersReducedMotion() {
	return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/**
 * A dialog that already fills the screen (the phone shape of the source panel
 * and the rule dialogs) has no room to scale into, so it takes the sheet path
 * and slides in from the bottom edge.
 */
function isFullBleed(dialog: HTMLDialogElement) {
	const rect = dialog.getBoundingClientRect();
	if (rect.width < window.innerWidth * 0.9) return false;
	return rect.height >= window.innerHeight * 0.9;
}

/**
 * `data-sheet="bottom"` is the *phone* shape of a dialog. At `lg` most of them
 * become a floating card in the middle of the window — the rules shop, the
 * rules manager, the trace panel and the filter sheet all do — and a card that
 * rises from the bottom edge travels a distance it does not live at, which
 * reads as the panel overshooting its own position before it settles.
 *
 * So the slide is decided by the shape that is on screen now, not by the
 * attribute alone: a sheet only slides when it actually hangs off the bottom.
 */
function sitsOnBottomEdge(dialog: HTMLDialogElement) {
	const rect = dialog.getBoundingClientRect();
	if (rect.height <= 0) return false;
	if (rect.bottom < window.innerHeight - 8) return false;
	/* A sheet spans the window; the `lg` card does not. Asking for the width too
	   keeps a floating card from ever inheriting the sheet's full-height travel
	   if it happens to end up near the bottom edge. */
	return rect.width >= window.innerWidth * 0.9;
}

type Shape = 'trailing' | 'sheet' | 'pop';

function shapeOf(dialog: HTMLDialogElement): Shape {
	if (dialog.dataset.sheet === 'trailing') return 'trailing';
	if (dialog.dataset.sheet === 'bottom' && sitsOnBottomEdge(dialog)) return 'sheet';
	if (isFullBleed(dialog)) return 'sheet';
	return 'pop';
}

function entryKeyframe(shape: Shape) {
	/*
	 * Nothing here fades a sheet, because a sheet is opaque and large: animating
	 * its opacity shows the page through it, so the grid ghosts past underneath
	 * while it travels. The scrim carries the fade; the sheet only moves.
	 *
	 * A trailing sheet is the small floating panel, so it pops instead of
	 * sliding a whole screen — a short travel and a touch of scale, transform
	 * only (it carries a `backdrop-filter`, and animating opacity across that
	 * makes the blur flash over a video, which is what a broken pop looks like).
	 */
	switch (shape) {
		case 'trailing':
			return { opacity: 1, transform: 'translateX(14%) scale(0.985)' };
		case 'sheet':
			return { opacity: 1, transform: 'translateY(100%)' };
		default:
			return { opacity: 0, transform: 'translateY(10px) scale(0.98)' };
	}
}

/** Sheets travel further, so they need a little longer to settle. */
function entryDuration(shape: Shape) {
	return shape === 'sheet' ? 420 : 320;
}

function entryEasing(shape: Shape) {
	return shape === 'sheet' ? SHEET : ENTER;
}

/**
 * Scrim inside the dialog instead of `::backdrop`: the pseudo-element vanishes
 * the moment `close()` runs, so it could never animate out. A real element can.
 */
function ensureScrim(dialog: HTMLDialogElement): HTMLElement {
	let scrim = dialog.querySelector<HTMLElement>(':scope > .dialog-scrim');
	if (!scrim) {
		scrim = document.createElement('div');
		scrim.className = 'dialog-scrim';
		scrim.setAttribute('aria-hidden', 'true');
		dialog.prepend(scrim);
	}
	return scrim;
}

export function showDialog(dialog: HTMLDialogElement) {
	if (dialog.open) return;
	const scrim = ensureScrim(dialog);
	dialog.showModal();
	/* `showModal()` hides every open popover, and the toaster host is one — so
	   the toast layer is re-shown here, above the dialog it just opened under. */
	raiseToastLayer();
	const reduced = prefersReducedMotion();
	/*
	 * A dialog's first open builds the scrim here, in the same task as
	 * `showModal()`. WebKit drops a WAAPI animation started on a node it has not
	 * laid out yet, and it only does so once the root carries the UI scale's
	 * `zoom` — which is why the backdrop snapped to full black on a first open
	 * and animated on every later one. Reading the box forces the style and
	 * layout flush that lets the animation take.
	 */
	void scrim.offsetWidth;
	scrim.animate([{ opacity: 0 }, { opacity: 1 }], {
		duration: reduced ? SCRIM_FADE_REDUCED : SCRIM_FADE,
		easing: WASH,
		fill: 'both'
	});
	/* Reduced motion keeps the wash and drops the travel: the sheet is simply
	   there, under a backdrop that has faded in. */
	if (reduced) return;
	const shape = shapeOf(dialog);
	const sheet = dialog.querySelector<HTMLElement>(':scope > :not(.dialog-scrim)') ?? dialog;
	sheet.animate([entryKeyframe(shape), { opacity: 1, transform: 'none' }], {
		duration: entryDuration(shape),
		easing: entryEasing(shape)
	});
}

export function hideDialog(dialog: HTMLDialogElement) {
	if (!dialog.open || dialog.dataset.closing === 'true') return;
	const reduced = prefersReducedMotion();
	const scrim = dialog.querySelector<HTMLElement>(':scope > .dialog-scrim');
	dialog.dataset.closing = 'true';
	const wash = scrim?.animate([{ opacity: 1 }, { opacity: 0 }], {
		duration: reduced ? 120 : 170,
		easing: EXIT,
		fill: 'forwards'
	});
	const sheet = dialog.querySelector<HTMLElement>(':scope > :not(.dialog-scrim)') ?? dialog;
	const closing = shapeOf(dialog);
	const travel = reduced
		? null
		: sheet.animate([{ opacity: 1, transform: 'none' }, entryKeyframe(closing)], {
				duration: 170,
				easing: EXIT,
				fill: 'forwards'
			});
	const finish = () => {
		/* Close first: cancelling the travel before the dialog is gone puts the
		   panel back at its resting position for a frame, which reads as the card
		   snapping back after it has already left. */
		dialog.close();
		delete dialog.dataset.closing;
		sheet.getAnimations().forEach((running) => running.cancel());
		scrim?.getAnimations().forEach((running) => running.cancel());
	};
	/* The wash is the thing that has to finish; the travel rides along with it. */
	(travel ?? wash)?.finished.then(finish, finish);
}

/**
 * Progressive enhancement for `<dialog closedby="any">`.
 *
 * Browsers without the `closedby` attribute (currently Safari) still close
 * modals with Esc and the back gesture, but clicking the backdrop is lost.
 * This adds the missing light-dismiss behaviour.
 *
 * Call it once per dialog; it is a no-op when `closedby` is natively supported.
 */
export function enableLightDismissFallback(dialog: HTMLDialogElement): () => void {
	const onCancel = (event: Event) => {
		/* Esc and (where supported) backdrop dismissal: animate before closing. */
		event.preventDefault();
		hideDialog(dialog);
	};
	dialog.addEventListener('cancel', onCancel);

	if ('closedBy' in HTMLDialogElement.prototype) {
		return () => dialog.removeEventListener('cancel', onCancel);
	}

	const isOutside = (event: PointerEvent) => {
		const rect = dialog.getBoundingClientRect();
		return (
			event.clientX < rect.left ||
			event.clientX > rect.right ||
			event.clientY < rect.top ||
			event.clientY > rect.bottom
		);
	};

	let pressedOutside = false;

	const onPointerDown = (event: PointerEvent) => {
		pressedOutside = isOutside(event);
	};

	const onPointerUp = (event: PointerEvent) => {
		// Require the press and the release to both be outside so that a
		// text-selection drag ending on the backdrop does not dismiss.
		if (pressedOutside && isOutside(event)) hideDialog(dialog);
		pressedOutside = false;
	};

	dialog.addEventListener('pointerdown', onPointerDown);
	dialog.addEventListener('pointerup', onPointerUp);

	return () => {
		dialog.removeEventListener('cancel', onCancel);
		dialog.removeEventListener('pointerdown', onPointerDown);
		dialog.removeEventListener('pointerup', onPointerUp);
	};
}
