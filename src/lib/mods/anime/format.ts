/** Small formatters shared by the anime panel and its dialogs. */

/** `842` → `842 毫秒`, `1830` → `1.8 秒`. */
export function formatElapsed(ms: number): string {
	if (!Number.isFinite(ms) || ms <= 0) return '';
	if (ms < 1000) return `${Math.round(ms)} 毫秒`;
	return `${(ms / 1000).toFixed(1)} 秒`;
}

/** Unix seconds → `2026/02/11`; blank for a missing timestamp. */
export function formatDay(seconds: number): string {
	if (!seconds) return '';
	const date = new Date(seconds * 1000);
	return `${date.getFullYear()}/${date.getMonth() + 1}/${date.getDate()}`;
}

/** The site a result lives on, for honest provenance next to the title. */
export function hostOf(url: string): string {
	try {
		return new URL(url).hostname;
	} catch {
		return '';
	}
}

/** Kazumi rules carry two independent modes; show both, tersely. */
export function modeSummary(rule: { searchMode?: string; chapterMode?: string }): string {
	const search = rule.searchMode === 'api' ? 'API 搜索' : 'XPath 搜索';
	const chapter = rule.chapterMode === 'api' ? 'API 剧集' : 'XPath 剧集';
	return `${search} · ${chapter}`;
}

/** An episode's name, falling back to its position when the rule names nothing. */
export function episodeLabel(identifiers: string[], index: number): string {
	const name = identifiers[index]?.trim();
	return name || `第 ${index + 1} 集`;
}

/** Up to `max` characters, ellipsised — for the trace panel's raw body. */
export function clampText(text: string, max: number): string {
	if (text.length <= max) return text;
	return `${text.slice(0, max)}\n…（已截断，共 ${text.length.toLocaleString('zh-CN')} 字符）`;
}
