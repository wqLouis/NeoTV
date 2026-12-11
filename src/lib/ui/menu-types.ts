import type { Component } from 'svelte';

export type MenuIcon = Component<{
	size?: number | string;
	weight?: 'thin' | 'light' | 'regular' | 'bold' | 'fill' | 'duotone';
	class?: string;
	color?: string;
	'aria-hidden'?: boolean | 'true' | 'false';
	role?: string;
}>;

export interface MenuItem {
	id: string;
	label: string;
	icon?: MenuIcon;
	shortcut?: string;
	checked?: boolean;
	disabled?: boolean;
	danger?: boolean;
	separatorBefore?: boolean;
	heading?: string;
	onSelect?: () => void;
}
