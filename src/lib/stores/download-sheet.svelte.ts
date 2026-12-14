/**
 * Global trigger state for the poster-menu download configuration sheet.
 *
 * Mounted once in `+layout.svelte` so right-clicking any poster (Home, Browse,
 * Search, etc.) opens the full source + episode download dialog without each
 * page managing its own sheet instance.
 */
export interface DownloadSheetSubject {
	title: string;
	cover?: string;
}

class DownloadSheetStore {
	open = $state(false);
	subject = $state<DownloadSheetSubject | null>(null);

	show(subject: { title: string; cover?: string; cover_url?: string }) {
		this.subject = {
			title: subject.title,
			cover: subject.cover_url || subject.cover || ''
		};
		this.open = true;
	}

	close() {
		this.open = false;
	}
}

export const downloadSheet = new DownloadSheetStore();
