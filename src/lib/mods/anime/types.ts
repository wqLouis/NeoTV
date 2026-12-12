/**
 * The Kazumi-compatible rule engine's wire types.
 *
 * These mirror `src-tauri/src/mods/anime/schema.rs` field for field: every
 * payload crosses the IPC boundary camelCase, and the rule itself keeps
 * Kazumi's own JSON keys (`baseURL`, `searchURL`, `muliSources`, `type`, …).
 */

/** Repository mirror offered by the Rust mod. */
export type Mirror = 'direct' | 'ghProxy' | 'ghfast';

export const MIRRORS: { value: Mirror; label: string; description: string }[] = [
	{ value: 'direct', label: '直连', description: '直接访问 GitHub' },
	{ value: 'ghProxy', label: 'ghProxy', description: '经 gh-proxy.org 转发' },
	{ value: 'ghfast', label: 'ghfast', description: '经 ghfast.top 转发' }
];

/** Default repository, the same value the Rust store seeds. */
export const DEFAULT_REPO_URL = 'https://raw.githubusercontent.com/Predidit/KazumiRules/main/';

/**
 * A Kazumi plugin rule. The shape is literally Kazumi's `plugins.dart` schema;
 * unknown keys are preserved by the backend, so this type is deliberately
 * permissive at the edges.
 */
export interface KazumiRule {
	api: string;
	type: string;
	name: string;
	version: string;
	muliSources: boolean;
	useWebview: boolean;
	useNativePlayer: boolean;
	usePost: boolean;
	useLegacyParser: boolean;
	adBlocker: boolean;
	userAgent: string;
	baseURL: string;
	searchURL: string;
	searchList: string;
	searchName: string;
	searchResult: string;
	chapterRoads: string;
	chapterResult: string;
	referer: string;
	/** `"xpath"` or `"api"`. */
	searchMode: string;
	/** `"xpath"` or `"api"`. */
	chapterMode: string;
	searchApiConfig?: unknown;
	chapterApiConfig?: unknown;
	antiCrawlerConfig?: { enabled?: boolean } & Record<string, unknown>;
	[key: string]: unknown;
}

export interface RuleEntry {
	/** Lowercased rule name, Kazumi's `pluginNameKey`. */
	id: string;
	rule: KazumiRule;
	enabled: boolean;
	/** Unix seconds. */
	installedAt: number;
	updatedAt: number;
	sourceRepo: string | null;
}

export interface RepoEntry {
	name: string;
	version: string;
	lastUpdate: number;
	antiCrawlerEnabled: boolean;
	useNativePlayer: boolean;
	installed: boolean;
	installedVersion: string | null;
}

export interface RepoCatalog {
	repo: string;
	mirror: string;
	entries: RepoEntry[];
}

export interface SearchItem {
	name: string;
	/** Absolute URL, already normalised against the rule's `baseURL`. */
	source: string;
}

/** Playback road: `identifiers[i]` names `urls[i]`. */
export interface Road {
	name: string;
	identifiers: string[];
	urls: string[];
}

export interface RuleSearchOutcome {
	ruleId: string;
	ruleName: string;
	items: SearchItem[];
	error: AnimeError | null;
	elapsedMs: number;
}

export interface MediaResolution {
	url: string;
	/** `"hls"` or `"native"`. */
	kind: string;
	/** `"static"` or `"webview"`. */
	strategy: string;
	/** UA + referer for segment fetches (not wired into the player yet). */
	headers: Record<string, string>;
	pageUrl: string;
}

export interface AnimeSettings {
	repoUrl: string;
	mirror: Mirror;
}

/** What `anime_rule_trace` saw before parsing. */
export interface SearchTrace {
	raw: string;
	items: SearchItem[];
	diagnostics: string[];
	/** True when the rule parses a JSON API rather than HTML. */
	json: boolean;
}

/** The backend's typed failure codes, plus the two the UI can raise itself. */
export type AnimeErrorCode =
	| 'bad_rule'
	| 'http'
	| 'timeout'
	| 'no_results'
	| 'captcha_required'
	| 'parse'
	| 'unsupported'
	| 'webview_required'
	| 'io'
	| 'not_found'
	| 'conflict'
	| 'not_desktop'
	| 'unknown';

export interface AnimeError {
	code: AnimeErrorCode | string;
	message: string;
	details?: string;
}
