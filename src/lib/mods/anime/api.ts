/**
 * IPC client for the anime mod.
 *
 * Every command here is synchronous with the backend's own list — see
 * `docs/ANIME_MOD.md`. Three conventions matter:
 *
 * 1. Tauri v2 passes JS argument keys straight to the command's parameter
 *    names, so they stay camelCase (`ruleId`, `episodeUrl`, `repoUrl`, …).
 * 2. A rejected invoke is normalised into a typed {@link AnimeError} with the
 *    backend's `{ code, message, details }`; the UI switches on `code` instead
 *    of matching English strings.
 * 3. An invoke that never settles would leave the screen on a spinner forever,
 *    so each call races a deadline sized to what the command actually does
 *    (a webview probe is allowed ~25 s, a rule list is not).
 */
import { invoke, isTauri } from '@tauri-apps/api/core';
import { DeadlineError, withDeadline } from '#lib/api/ipc';
import type {
	AnimeError,
	AnimeErrorCode,
	AnimeSettings,
	KazumiRule,
	MediaResolution,
	Mirror,
	RepoCatalog,
	Road,
	RuleEntry,
	RuleSearchOutcome,
	SearchItem,
	SearchTrace
} from './types';

export const NOT_DESKTOP_MESSAGE = '请在桌面应用中使用';

/** True inside the Tauri shell; false in the browser preview and SSR. */
export function isDesktop(): boolean {
	try {
		return isTauri();
	} catch {
		return false;
	}
}

/** A rejected IPC call, carrying the backend's error code. */
export class AnimeFailure extends Error implements AnimeError {
	code: string;
	details?: string;

	constructor(error: AnimeError) {
		super(error.message);
		this.name = 'AnimeFailure';
		this.code = error.code;
		this.details = error.details;
	}
}

/** Anything a promise can reject with → the mod's typed error. */
export function toAnimeError(error: unknown): AnimeError {
	if (error instanceof AnimeFailure) {
		return { code: error.code, message: error.message, details: error.details };
	}
	if (error instanceof DeadlineError) {
		return { code: 'timeout', message: error.message };
	}
	if (typeof error === 'string' && error) {
		return { code: 'unknown', message: error };
	}
	if (error && typeof error === 'object') {
		const value = error as Record<string, unknown>;
		const code = typeof value.code === 'string' ? value.code : null;
		const message = typeof value.message === 'string' ? value.message : null;
		if (code || message) {
			return {
				code: code ?? 'unknown',
				message: message ?? '请求失败',
				details: typeof value.details === 'string' ? value.details : undefined
			};
		}
	}
	return { code: 'unknown', message: '请求失败，请稍后再试' };
}

/**
 * Why a call could not run, in the product's own language.
 *
 * The backend's messages are short English diagnostics; the card shows the
 * Chinese title and recovery, and keeps the raw text for the details row.
 */
export function describeAnimeError(error: AnimeError | null): {
	title: string;
	detail: string;
} {
	switch (error?.code) {
		case 'not_desktop':
			return {
				title: NOT_DESKTOP_MESSAGE,
				detail: '番剧规则需要桌面端的抓取与嗅探能力，浏览器预览里无法运行。'
			};
		case 'bad_rule':
			return {
				title: '规则不完整',
				detail: '这条规则的搜索或剧集配置有问题，可以更新或换一条规则。'
			};
		case 'http':
			return {
				title: '站点无法访问',
				detail: '规则指向的站点拒绝了请求，稍后重试或换一条规则。'
			};
		case 'timeout':
			return { title: '请求超时', detail: '站点响应太慢，可以重试，或换一条规则。' };
		case 'no_results':
			return { title: '没有匹配到内容', detail: '换个更短的关键词，或换一条规则试试。' };
		case 'captcha_required':
			return {
				title: '站点要求人机验证',
				detail: '这条规则所在的站点暂时拦住了自动请求，可以过一会儿重试。'
			};
		case 'parse':
			return {
				title: '页面结构变了',
				detail: '选择器没有匹配到内容，规则可能需要更新。'
			};
		case 'webview_required':
			return {
				title: '需要解析播放流',
				detail: '这条线路要在内嵌页面里等播放器真正发起请求。'
			};
		case 'unsupported':
			return { title: '当前环境不支持', detail: '这个功能需要桌面应用的完整能力。' };
		case 'io':
			return { title: '本地存储读写失败', detail: '规则文件无法写入，请检查磁盘权限。' };
		case 'not_found':
			return { title: '找不到这条规则', detail: '它可能已被删除，刷新规则列表后再试。' };
		case 'conflict':
			return { title: '规则已存在', detail: '同名规则已经安装过了。' };
		default:
			return {
				title: error?.message || '出了点问题',
				detail: '请重试，或在规则库里换一条规则。'
			};
	}
}

/**
 * Deadlines, in milliseconds.
 *
 * `probe` gets 30 s because the Rust side deliberately spends up to 25 s
 * sniffing a hidden webview; everything else is sized to one HTTP round trip.
 */
const DEADLINES = {
	list: 8_000,
	get: 8_000,
	save: 10_000,
	delete: 10_000,
	enabled: 10_000,
	import: 20_000,
	export: 20_000,
	catalog: 30_000,
	install: 30_000,
	updateAll: 180_000,
	settings: 8_000,
	search: 30_000,
	ruleSearch: 25_000,
	chapters: 30_000,
	trace: 25_000,
	media: 20_000,
	probe: 30_000
} as const;

async function call<T>(
	command: string,
	args: Record<string, unknown> | undefined,
	deadline: number
): Promise<T> {
	if (!isDesktop()) {
		throw new AnimeFailure({ code: 'not_desktop', message: NOT_DESKTOP_MESSAGE });
	}
	try {
		return await withDeadline(invoke<T>(command, args), deadline);
	} catch (error) {
		throw new AnimeFailure(toAnimeError(error));
	}
}

/** The optional repository override both the catalogue and installs accept. */
export interface RepoTarget {
	repoUrl?: string;
	mirror?: Mirror;
}

function repoTargetArgs(target?: RepoTarget): Record<string, unknown> | undefined {
	if (!target?.repoUrl && !target?.mirror) return undefined;
	const args: Record<string, unknown> = {};
	if (target.repoUrl) args.repoUrl = target.repoUrl;
	if (target.mirror) args.mirror = target.mirror;
	return args;
}

export const animeApi = {
	/* ---------------------------------------------------------------- rules */

	listRules: () => call<RuleEntry[]>('anime_rules_list', undefined, DEADLINES.list),

	getRule: (id: string) => call<RuleEntry>('anime_rule_get', { id }, DEADLINES.get),

	saveRule: (rule: KazumiRule) => call<RuleEntry>('anime_rule_save', { rule }, DEADLINES.save),

	deleteRule: (id: string) => call<void>('anime_rule_delete', { id }, DEADLINES.delete),

	setRuleEnabled: (id: string, enabled: boolean) =>
		call<RuleEntry>('anime_rule_set_enabled', { id, enabled }, DEADLINES.enabled),

	/** Accepts one rule, an array, or `{ rules: [] }`. */
	importRules: (json: string) => call<RuleEntry[]>('anime_rule_import', { json }, DEADLINES.import),

	/** `ids` omitted exports every installed rule. */
	exportRules: (ids?: string[]) =>
		call<string>(
			'anime_rule_export',
			ids && ids.length > 0 ? { ids } : undefined,
			DEADLINES.export
		),

	/* ----------------------------------------------------------- repository */

	catalog: (target?: RepoTarget) =>
		call<RepoCatalog>('anime_rule_catalog', repoTargetArgs(target), DEADLINES.catalog),

	installRule: (name: string, target?: RepoTarget) =>
		call<RuleEntry>('anime_rule_install', { name, ...repoTargetArgs(target) }, DEADLINES.install),

	updateAll: (target?: RepoTarget) =>
		call<RuleEntry[]>('anime_rule_update_all', repoTargetArgs(target), DEADLINES.updateAll),

	getSettings: () => call<AnimeSettings>('anime_settings_get', undefined, DEADLINES.settings),

	setSettings: (settings: AnimeSettings) =>
		call<void>(
			'anime_settings_set',
			{ repoUrl: settings.repoUrl, mirror: settings.mirror },
			DEADLINES.settings
		),

	/* --------------------------------------------------------------- search */

	/** Concurrent across rules; the backend budgets 20 s per rule. */
	search: (keyword: string, ruleIds?: string[]) =>
		call<RuleSearchOutcome[]>(
			'anime_search',
			ruleIds && ruleIds.length > 0 ? { keyword, ruleIds } : { keyword },
			DEADLINES.search
		),

	ruleSearch: (ruleId: string, keyword: string) =>
		call<SearchItem[]>('anime_rule_search', { ruleId, keyword }, DEADLINES.ruleSearch),

	chapters: (ruleId: string, source: string) =>
		call<Road[]>('anime_rule_chapters', { ruleId, source }, DEADLINES.chapters),

	trace: (ruleId: string, keyword: string) =>
		call<SearchTrace>('anime_rule_trace', { ruleId, keyword }, DEADLINES.trace),

	/* ------------------------------------------------------------- playback */

	/** Static pass only: fails with `webview_required` when JS builds the URL. */
	media: (ruleId: string, episodeUrl: string) =>
		call<MediaResolution>('anime_rule_media', { ruleId, episodeUrl }, DEADLINES.media),

	/** Static pass, then a hidden webview sniffer (25 s budget). */
	probe: (ruleId: string, episodeUrl: string) =>
		call<MediaResolution>('anime_probe_media', { ruleId, episodeUrl }, DEADLINES.probe)
};

export type AnimeApi = typeof animeApi;

/** Narrows the backend's string code to the known set, for exhaustiveness. */
export function isAnimeErrorCode(code: string): code is AnimeErrorCode {
	return [
		'bad_rule',
		'http',
		'timeout',
		'no_results',
		'captcha_required',
		'parse',
		'unsupported',
		'webview_required',
		'io',
		'not_found',
		'conflict',
		'not_desktop',
		'unknown'
	].includes(code);
}
