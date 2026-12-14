import { Play, Heart, Copy } from 'phosphor-svelte';
import { toast } from 'svelte-sonner';
import { favouritesStore } from '#lib/stores/favourites.svelte';
import type { MenuItem } from '#lib/ui/menu-types';

export interface SubjectMenuInput {
	id: string;
	source: string;
	title: string;
	cover?: string;
	onOpen: () => void;
}

export function toggleSubjectFavourite(item: Omit<SubjectMenuInput, 'onOpen'>) {
	if (favouritesStore.has(item.id, item.source)) {
		favouritesStore.remove(item.id, item.source);
		toast.success('已从收藏移出');
	} else {
		favouritesStore.add({
			id: item.id,
			source: item.source,
			title: item.title,
			cover: item.cover ?? ''
		});
		toast.success('已加入收藏');
	}
}

export function buildSubjectMenu(item: SubjectMenuInput): MenuItem[] {
	const saved = favouritesStore.has(item.id, item.source);
	return [
		{ id: 'play', label: '立即播放', icon: Play, onSelect: item.onOpen },
		{
			id: 'favourite',
			label: saved ? '移出收藏' : '加入收藏',
			icon: Heart,
			onSelect: () => toggleSubjectFavourite(item)
		},
		{
			id: 'copy',
			label: '复制片名',
			icon: Copy,
			separatorBefore: true,
			onSelect: () => {
				navigator.clipboard
					.writeText(item.title)
					.then(() => toast.success('已复制片名'))
					.catch(() => toast.error('无法访问剪贴板'));
			}
		}
	];
}
