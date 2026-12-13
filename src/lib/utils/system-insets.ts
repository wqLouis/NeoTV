/**
 * System insets and the areas Android reserves for itself.
 *
 * A WebView does not populate `env(safe-area-inset-*)`, so the Android host
 * (MainActivity.kt) reads WindowInsets and writes them to the document root as
 * `--inset-*` / `--gesture-*`. layout.css derives the tokens the chrome uses:
 *
 *   --safe-top     status bar + display cutout
 *   --safe-*       navigation bar + cutout on the remaining edges
 *   --danger-*     the system gesture zones: the home swipe strip along the
 *                  bottom edge, the back swipe strips down the vertical edges
 *
 * Anything that can be swiped (the draggable tab bar, the rails) or that must
 * stay tappable (the toolbar) is padded out of the danger zones.
 */
export interface SystemInsets {
	top: number;
	right: number;
	bottom: number;
	left: number;
	gestureBottom: number;
	gestureSide: number;
	/* Radius of the rounded display corners; not an inset, but it shaves the
	   corner area all the same. 0 on square panels or where it cannot be read. */
	cornerRadius: number;
}

interface AndroidBridge {
	insets(): string;
	setImmersive(value: boolean): void;
	setDark(value: boolean): void;
	setOrientation(mode: 'landscape' | 'portrait' | 'auto'): void;
}

function bridge(): AndroidBridge | null {
	if (typeof window === 'undefined') return null;
	const candidate = (window as unknown as { NeoTVAndroid?: AndroidBridge }).NeoTVAndroid;
	return candidate && typeof candidate.insets === 'function' ? candidate : null;
}

/** Publish the insets to CSS. Unset values fall back to `env()` in layout.css. */
export function applySystemInsets(insets: SystemInsets) {
	const style = document.documentElement.style;
	style.setProperty('--inset-top', `${insets.top}px`);
	style.setProperty('--inset-right', `${insets.right}px`);
	style.setProperty('--inset-bottom', `${insets.bottom}px`);
	style.setProperty('--inset-left', `${insets.left}px`);
	style.setProperty('--gesture-bottom', `${insets.gestureBottom}px`);
	style.setProperty('--gesture-side', `${insets.gestureSide}px`);
	style.setProperty('--corner-radius', `${insets.cornerRadius}px`);
}

function parse(json: string): SystemInsets | null {
	try {
		const raw = JSON.parse(json) as Partial<SystemInsets>;
		const read = (key: keyof SystemInsets) => {
			const value = Number(raw[key]);
			return Number.isFinite(value) && value > 0 ? value : 0;
		};
		return {
			top: read('top'),
			right: read('right'),
			bottom: read('bottom'),
			left: read('left'),
			gestureBottom: read('gestureBottom'),
			gestureSide: read('gestureSide'),
			cornerRadius: read('cornerRadius')
		};
	} catch {
		return null;
	}
}

/**
 * Read the current insets from the host, then follow rotation, cutout and
 * bar-visibility changes. Returns a teardown function.
 */
export function initSystemInsets(): () => void {
	const host = bridge();

	const sync = () => {
		if (!host) return;
		const insets = parse(host.insets());
		if (insets) applySystemInsets(insets);
	};

	/* A reload clears the inline variables, so ask once on boot. */
	sync();

	/* The host pushes every later change; listening without a bridge keeps a
	   future host that only raises the event working. */
	const onPush = (event: Event) => {
		const detail = (event as CustomEvent<SystemInsets>).detail;
		if (detail) applySystemInsets(detail);
	};
	/* Backstop for a host that changes the values without an event. */
	const onResize = () => sync();

	window.addEventListener('neotv:insets', onPush);
	window.addEventListener('resize', onResize);

	return () => {
		window.removeEventListener('neotv:insets', onPush);
		window.removeEventListener('resize', onResize);
	};
}

/** Full-screen the system bars for the player; restore them on the way out. */
export function setImmersive(value: boolean) {
	bridge()?.setImmersive(value);
	/* The surface is black either way, so the palette follows it: toasts and
	   anything else portaled to <body> would otherwise stay in the light theme. */
	if (typeof document === 'undefined') return;
	if (value) document.documentElement.dataset.surface = 'player';
	else delete document.documentElement.dataset.surface;
}

/**
 * Ask the host for a screen orientation. Only the Android host implements it:
 * the video surface is the one screen that wants landscape, and locking it keeps
 * the player from flipping back when the phone is laid down. `auto` hands the
 * screen back to the system.
 */
export function setOrientation(mode: 'landscape' | 'portrait' | 'auto') {
	bridge()?.setOrientation?.(mode);
}

/** Match the system bar icons to the app theme (not just the OS setting). */
export function setSystemBarAppearance(dark: boolean) {
	bridge()?.setDark(dark);
}
