/**
 * Open/close motion for native modal sheets.
 *
 * Web Animations instead of CSS transitions on `display`: WebKitGTK does not
 * support `transition-behavior: allow-discrete` for top-layer elements, so a
 * CSS-only exit snaps there. This runs the exit first, then closes.
 */
const ENTER = 'cubic-bezier(0.16, 1, 0.3, 1)';
const EXIT = 'cubic-bezier(0.4, 0, 1, 1)';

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

function entryKeyframe(dialog: HTMLDialogElement) {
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
	if (dialog.dataset.sheet === 'trailing') {
		return { opacity: 1, transform: 'translateX(14%) scale(0.985)' };
	}
	if (dialog.dataset.sheet === 'bottom' || isFullBleed(dialog)) {
		return { opacity: 1, transform: 'translateY(100%)' };
	}
	return { opacity: 0, transform: 'translateY(10px) scale(0.98)' };
}

/** Sheets travel further, so they need a little longer to settle. */
function entryDuration(dialog: HTMLDialogElement) {
	if (dialog.dataset.sheet === 'bottom' || isFullBleed(dialog)) return 420;
	return 320;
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
	if (prefersReducedMotion()) return;
	scrim.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 220, easing: ENTER, fill: 'both' });
	const sheet = dialog.querySelector<HTMLElement>(':scope > :not(.dialog-scrim)') ?? dialog;
	sheet.animate([entryKeyframe(dialog), { opacity: 1, transform: 'none' }], {
		duration: entryDuration(dialog),
		easing: ENTER
	});
}

export function hideDialog(dialog: HTMLDialogElement) {
	if (!dialog.open || dialog.dataset.closing === 'true') return;
	if (prefersReducedMotion()) {
		dialog.close();
		return;
	}
	const scrim = dialog.querySelector<HTMLElement>(':scope > .dialog-scrim');
	dialog.dataset.closing = 'true';
	scrim?.animate([{ opacity: 1 }, { opacity: 0 }], {
		duration: 170,
		easing: EXIT,
		fill: 'forwards'
	});
	const sheet = dialog.querySelector<HTMLElement>(':scope > :not(.dialog-scrim)') ?? dialog;
	const animation = sheet.animate([{ opacity: 1, transform: 'none' }, entryKeyframe(dialog)], {
		duration: 170,
		easing: EXIT,
		fill: 'forwards'
	});
	const finish = () => {
		sheet.getAnimations().forEach((running) => running.cancel());
		scrim?.getAnimations().forEach((running) => running.cancel());
		delete dialog.dataset.closing;
		dialog.close();
	};
	animation.finished.then(finish, finish);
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
