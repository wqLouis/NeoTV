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

function entryKeyframe(dialog: HTMLDialogElement) {
	if (dialog.dataset.sheet === 'trailing') return { opacity: 0, transform: 'translateX(20%)' };
	if (dialog.dataset.sheet === 'bottom') return { opacity: 0.5, transform: 'translateY(100%)' };
	return { opacity: 0, transform: 'translateY(10px) scale(0.98)' };
}

/** Sheets travel further, so they need a little longer to settle. */
function entryDuration(dialog: HTMLDialogElement) {
	return dialog.dataset.sheet === 'bottom' ? 420 : 320;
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
	const sheet = dialog.querySelector<HTMLElement>(':scope > :not(.dialog-scrim)') ?? dialog;
	const scrim = dialog.querySelector<HTMLElement>(':scope > .dialog-scrim');
	dialog.dataset.closing = 'true';
	if (scrim) {
		scrim.animate([{ opacity: 1 }, { opacity: 0 }], {
			duration: 170,
			easing: EXIT,
			fill: 'forwards'
		});
	}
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
