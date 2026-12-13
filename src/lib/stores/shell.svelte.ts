/**
 * Which chrome the shell is showing right now, published by `+layout.svelte`.
 *
 * Pages need to know because a few affordances only exist in one form: the
 * browse pin writes a saved query into the sidebar, and a tablet's icon rail has
 * no sidebar to write into. Rendering the button there offered a control whose
 * result the viewer could never reach.
 *
 * Kept separate from the settings store: this is the shell's own observation
 * (viewport + pointer + the desktop-layout override), not a preference.
 */
export type ShellMode = 'tabbar' | 'rail' | 'sidebar';

let mode = $state<ShellMode>('sidebar');

export const shellStore = {
	get mode() {
		return mode;
	},
	set(next: ShellMode) {
		mode = next;
	}
};
