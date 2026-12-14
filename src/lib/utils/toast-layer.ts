/**
 * Toasts belong in the top layer.
 *
 * A `<dialog>` opened with `showModal()` paints above every ordinary node in the
 * page, and its scrim paints with it — so a toast raised from inside the source
 * sheet (a line with no playlist, an install that failed) was dimmed by the very
 * overlay it was reporting on.
 *
 * The toaster host is therefore promoted to a manual popover, which lives in the
 * same top layer as the dialog. Showing a modal dialog hides every open popover
 * by design, so the host is re-shown after each dialog opens and whenever a new
 * toast is inserted — the newest top-layer entry is the one that paints on top.
 *
 * Where the popover API is missing the host stays a normal node, which is the
 * old behaviour: the toast is still visible, only dimmed by a sheet's scrim.
 */

let host: HTMLElement | null = null;

/** The dialog that could be painting a scrim over the toasts, if any. */
function modalDialog(): Element | null {
	try {
		return document.querySelector('dialog:modal');
	} catch {
		/* WebKit without `:modal`: every dialog in this app is opened modally. */
		return document.querySelector('dialog[open]');
	}
}

function supportsPopover(element: HTMLElement): boolean {
	return typeof element.showPopover === 'function';
}

function isOpen(element: HTMLElement): boolean {
	try {
		return element.matches(':popover-open');
	} catch {
		return false;
	}
}

/** Makes the node a manual popover without touching its children or styles. */
function prepare(element: HTMLElement) {
	if (element.hasAttribute('popover')) return;
	element.setAttribute('popover', 'manual');
	element.setAttribute('data-toast-layer', '');
}

/**
 * Puts the toaster above every dialog on screen. Safe to call at any time,
 * including before a toast exists and from inside a dialog's open path.
 */
export function raiseToastLayer(): void {
	const element = host;
	if (!element || !supportsPopover(element)) return;
	prepare(element);
	try {
		/* The host may already be open, and `showPopover()` on an open popover
		   throws; closing first is what moves it to the end of the top layer. */
		if (isOpen(element)) element.hidePopover();
		element.showPopover();
	} catch {
		/* Not rendered yet (or hidden by an ancestor): the next toast retries. */
	}
}

/**
 * Binds the toaster inside `wrapper` and keeps it above dialogs. Returns the
 * cleanup for the component that owns the toaster.
 *
 * A manual popover is not closed by a newer one, but a modal dialog is exactly
 * the case that needs the re-show, and `showDialog()` asks for it directly.
 * The observer covers the other order — a toast raised while a sheet is already
 * open, which is the common one.
 */
export function installToastLayer(wrapper: HTMLElement): () => void {
	const section = wrapper.querySelector<HTMLElement>('section');
	if (!section) return () => {};

	host = section;
	raiseToastLayer();

	const observer = new MutationObserver(() => {
		/* An ordinary toast needs no lift. A modal dialog's scrim is the one thing
		   that can dim it, so only then is the host moved back to the top. */
		if (modalDialog()) raiseToastLayer();
	});
	observer.observe(section, { childList: true, subtree: true });

	return () => {
		observer.disconnect();
		if (host === section) host = null;
	};
}
