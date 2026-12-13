/**
 * Bangumi (bgm.tv) is the discovery layer for the 番剧 surface: what is
 * trending, what airs on which weekday, and what a keyword or filter matches.
 * It never returns a playable episode — Kazumi-compatible rules do that — so
 * everything here is metadata, normalised once so cards and the detail sheet
 * read a single shape.
 *
 * Fetching, normalisation and caching all live in Rust
 * (`src-tauri/src/mods/anime/bangumi.rs`), which owns the app's pooled HTTP client and its
 * tiered response cache. This module is the thin client over those commands: it
 * passes options through, maps the backend's `{ kind, message }` rejection onto
 * `BangumiError`, and keeps the deadline that turns a silent backend into a
 * state the UI already knows how to show.
 *
 * bgm.tv answers in two shapes, and the backend normalises both:
 *
 * - the "next" shape (`next.bgm.tv/p1/...`): `nameCN`, `metaTags`, `info`
 *   (a `"12话 / 2026年10月3日 / 龍輪直征 / ..."` line), an `airtime` block on the
 *   detail endpoint, a `platform` *object* (`{ typeCN: 'TV' }`), and a
 *   `rating.count` histogram as an array. It carries neither `date` nor
 *   `summary` outside the detail endpoint, which is why the air date and the
 *   episode count are recovered from `info` when nothing better exists.
 * - the v0 shape (`api.bgm.tv/v0/search/subjects`): `name_cn`, `meta_tags`,
 *   `date`, `eps`, `summary`, `platform` as a plain string, an array of
 *   `{ name, count }` tags and a `rating.count` keyed by score.
 *
 * `next.bgm.tv` occasionally refuses the trending feed; the backend falls back
 * to the Kazumi mirror (`api.kazumi.fyi`) for that one call. The mirror is a
 * fallback only — no setting, no other endpoint uses it.
 *
 * Outside Tauri — `bun run dev` in a browser — there is no Rust to call, so the
 * calls fall back to the SvelteKit `/api/proxy` plus the normaliser below,
 * which mirrors the Rust one. Rust is the source of truth: the browser path
 * exists only so the 番剧 surface stays inspectable without the desktop shell,
 * and it deliberately keeps no cache.
 */
import { invoke, isTauri } from '@tauri-apps/api/core';
import { withDeadline } from '#lib/api/ipc';

const TRENDING_URL = 'https://next.bgm.tv/p1/trending/subjects';
const CALENDAR_URL = 'https://next.bgm.tv/p1/calendar';
const SEARCH_URL = 'https://api.bgm.tv/v0/search/subjects';
const SUBJECT_URL = 'https://next.bgm.tv/p1/subjects';
/* Mirror for the trending grid: same subjects, next shape. Fallback only. */
const MIRROR_POPULAR_URL = 'https://api.kazumi.fyi/kazumi/v1/popular/subjects';

/* Per-attempt budget, and a retry after it: a single refusal should not turn
   into an error screen, but three silent attempts must still end. */
const ATTEMPT_TIMEOUT_MS = 12_000;
const ATTEMPTS = 3;

const TAG_LIMIT = 6;
/* Subject tags that say what kind of release this is, not what it is about.
   They are shown as `platform`, so repeating them in the tag row is noise. */
const PLATFORM_TAGS = new Set([
	'tv',
	'web',
	'ova',
	'oad',
	'剧场版',
	'动画电影',
	'mv',
	'cm',
	'pv',
	'其他'
]);

const WEEKDAY_LABELS = [
	'星期一',
	'星期二',
	'星期三',
	'星期四',
	'星期五',
	'星期六',
	'星期日'
] as const;

export class BangumiError extends Error {
	constructor(
		message: string,
		public readonly kind: 'network' | 'payload' | 'empty' = 'network'
	) {
		super(message);
		this.name = 'BangumiError';
	}
}

export type BangumiSort = 'heat' | 'rank' | 'date';

export interface BangumiSubject {
	id: number;
	/** Chinese title when the entry has one, else the original. */
	title: string;
	/** Original title, for the detail view's secondary line. */
	original: string;
	cover: string;
	score: number; // 0 when unrated
	rank: number; // 0 when unranked
	ratingTotal: number;
	airDate: string; // "2026-10-03" or ''
	airWeekday: number; // 1..7 or 0
	eps: number; // 0 when unknown
	platform: string; // 'TV' / 'WEB' / '剧场版' / ''
	tags: string[]; // metaTags / meta_tags / tags, minus pure platform tags, max ~6
	summary: string; // '' for next shape
	info: string; // the raw "12话 / 2026年10月3日 / ..." line, '' when absent
}

/**
 * The filter chips the 番剧 grid offers. `value` is the Bangumi tag itself, so a
 * caller can hand it straight to `searchSubjects({ tag })`; `全部` is the empty
 * filter. `国产` and `欧美` are Bangumi's own `中国` / `欧美` tags — only the
 * label is ours.
 */
export const BANGUMI_TAG_CHOICES: { value: string; label: string }[] = [
	{ value: '', label: '全部' },
	{ value: '日本', label: '日本' },
	{ value: '中国', label: '国产' },
	{ value: '欧美', label: '欧美' },
	{ value: '韩国', label: '韩国' },
	{ value: '搞笑', label: '搞笑' },
	{ value: '恋爱', label: '恋爱' },
	{ value: '校园', label: '校园' },
	{ value: '奇幻', label: '奇幻' },
	{ value: '战斗', label: '战斗' },
	{ value: '日常', label: '日常' },
	{ value: '科幻', label: '科幻' },
	{ value: '悬疑', label: '悬疑' }
];

export const BANGUMI_SORTS: { value: BangumiSort; label: string }[] = [
	{ value: 'heat', label: '热度' },
	{ value: 'rank', label: '排名' },
	{ value: 'date', label: '首播' }
];

/* ------------------------------------------------------------------ */
/* Payload reading                                                     */
/* ------------------------------------------------------------------ */

function asRecord(value: unknown): Record<string, unknown> | null {
	return typeof value === 'object' && value !== null && !Array.isArray(value)
		? (value as Record<string, unknown>)
		: null;
}

function asArray(value: unknown): unknown[] {
	return Array.isArray(value) ? value : [];
}

function asString(value: unknown): string {
	return typeof value === 'string' ? value : '';
}

/** Numbers arrive as numbers, numeric strings, or nothing at all. */
function asNumber(value: unknown): number {
	const parsed =
		typeof value === 'number' ? value : typeof value === 'string' ? Number(value) : Number.NaN;
	return Number.isFinite(parsed) ? parsed : 0;
}

function pad(value: number): string {
	return String(value).padStart(2, '0');
}

/** `2024-07-13` as-is, so a caller can sort or display it without parsing. */
function isoDate(value: string): string {
	const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(value.trim());
	return match ? `${match[1]}-${match[2]}-${match[3]}` : '';
}

/** The next shape hides the air date in `info`: `12话 / 2026年10月3日 / …`. */
function dateFromInfo(info: string): string {
	const match = /(\d{4})年(\d{1,2})月(\d{1,2})日/.exec(info);
	if (!match) return '';
	return `${match[1]}-${pad(Number(match[2]))}-${pad(Number(match[3]))}`;
}

/** The same line is the only episode count a trending entry has. */
function epsFromInfo(info: string): number {
	const match = /(\d{1,4})\s*话/.exec(info);
	return match ? Number(match[1]) : 0;
}

/** bgm.tv numbers weekdays 1 = 星期一 … 7 = 星期日. */
function weekdayOfDate(airDate: string): number {
	const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(airDate);
	if (!match) return 0;
	const day = new Date(
		Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3]))
	).getUTCDay();
	return day === 0 ? 7 : day;
}

/** `platform` is an object in the next shape and a string in v0. */
function normalizePlatform(value: unknown): string {
	const raw = typeof value === 'string' ? value : asString(asRecord(value)?.typeCN);
	const text = raw.trim();
	if (!text) return '';
	const lower = text.toLowerCase();
	if (lower === 'tv') return 'TV';
	if (lower === 'web') return 'WEB';
	if (lower === 'ova') return 'OVA';
	if (lower === 'oad') return 'OAD';
	return text;
}

/** Tag names, from either the string array or the `{ name }` array. */
function tagNames(record: Record<string, unknown>): string[] {
	const raw = record.metaTags ?? record.meta_tags ?? record.tags;
	return asArray(raw)
		.map((entry) => (typeof entry === 'string' ? entry : asString(asRecord(entry)?.name)))
		.map((name) => name.trim())
		.filter((name) => name.length > 0);
}

/**
 * Both shapes collapse into `BangumiSubject` here.
 *
 * This is the browser preview's copy of the backend's normaliser — same field
 * order, same fallbacks — so the preview renders what the desktop app renders.
 * A single malformed entry returns `null` and the caller drops it; the rest of
 * the page still renders.
 */
function normalizeSubject(raw: unknown, weekday = 0): BangumiSubject | null {
	const record = asRecord(raw);
	if (!record) return null;

	const id = asNumber(record.id);
	const original = asString(record.name);
	/* `nameCN` is the next shape, `name_cn` the v0 one, and a Chinese-only entry
	   repeats its title in both — so the fallback is the original, not ''. */
	const title = asString(record.nameCN) || asString(record.name_cn) || original;
	if (id <= 0 || !title) return null;

	const images = asRecord(record.images);
	const cover =
		asString(images?.large) ||
		asString(images?.common) ||
		asString(images?.medium) ||
		asString(images?.small) ||
		asString(images?.grid) ||
		asString(record.image);

	const rating = asRecord(record.rating);
	const info = asString(record.info);
	const airtime = asRecord(record.airtime);
	const airDate =
		isoDate(asString(record.date)) || isoDate(asString(airtime?.date)) || dateFromInfo(info);

	const names = tagNames(record);
	/* A next-shape entry without `platform` still lists `TV` / `剧场版` as a tag. */
	const platform =
		normalizePlatform(record.platform) ||
		normalizePlatform(names.find((name) => PLATFORM_TAGS.has(name.toLowerCase())));

	return {
		id,
		title,
		original: original || title,
		cover,
		score: asNumber(rating?.score),
		rank: asNumber(rating?.rank),
		ratingTotal: asNumber(rating?.total),
		airDate,
		/* The calendar's own key wins: it is bgm.tv's schedule, not a guess from a
		   date that may be missing. */
		airWeekday: weekday || asNumber(airtime?.weekday) || weekdayOfDate(airDate),
		eps: asNumber(record.eps) || epsFromInfo(info),
		platform,
		tags: [...new Set(names.filter((name) => !PLATFORM_TAGS.has(name.toLowerCase())))].slice(
			0,
			TAG_LIMIT
		),
		summary: asString(record.summary),
		info
	};
}

/**
 * Filters the unusable entries out of a list. `null` means the payload is not a
 * list at all, which is a real failure and worth an error.
 */
function subjectsOf(data: unknown, weekday = 0): BangumiSubject[] | null {
	if (!Array.isArray(data)) return null;
	const subjects: BangumiSubject[] = [];
	for (const entry of data) {
		/* Trending and calendar wrap each subject in `{ subject, count }`. */
		const subject = normalizeSubject(asRecord(entry)?.subject ?? entry, weekday);
		if (subject) subjects.push(subject);
	}
	return subjects;
}

/* ------------------------------------------------------------------ */
/* Transport                                                           */
/* ------------------------------------------------------------------ */

type PayloadCheck = (data: unknown) => boolean;

/**
 * A Rust rejection arrives as the typed `{ kind, message }` the module
 * serialises; anything else (a deadline, a command that is not registered) is a
 * transport failure with its own message.
 */
function toBangumiError(error: unknown): BangumiError {
	if (error instanceof BangumiError) return error;

	const record = asRecord(error);
	const message = asString(record?.message);
	if (record && message) {
		const kind = asString(record.kind);
		return new BangumiError(message, kind === 'payload' || kind === 'empty' ? kind : 'network');
	}

	const detail = error instanceof Error ? error.message : String(error);
	return new BangumiError(`番剧数据加载失败，请稍后重试（${detail}）`, 'network');
}

function sleep(ms: number): Promise<void> {
	return new Promise((resolve) => setTimeout(resolve, ms));
}

/**
 * One IPC round trip. The deadline is the transport's own: the backend bounds
 * each request well inside it, so an answer that never arrives means the
 * command is gone, not that bgm.tv is slow.
 */
async function callRust<T>(command: string, args?: Record<string, unknown>): Promise<T> {
	try {
		return await withDeadline(invoke<T>(command, args), ATTEMPT_TIMEOUT_MS + 3_000);
	} catch (error) {
		throw toBangumiError(error);
	}
}

/**
 * Runs `attempt`, retrying only transport failures: a payload the normaliser
 * rejected will be rejected the same way a moment later, and an empty answer is
 * final. Three tries in total, with a short backoff, so one refused feed does
 * not become an error screen but three silent ones still end.
 */
async function withRetries<T>(attempt: () => Promise<T>): Promise<T> {
	let lastError: BangumiError | null = null;

	for (let index = 0; index < ATTEMPTS; index++) {
		try {
			return await attempt();
		} catch (error) {
			lastError = toBangumiError(error);
			if (lastError.kind !== 'network') throw lastError;
		}
		if (index < ATTEMPTS - 1) await sleep(400 * (index + 1));
	}

	throw lastError ?? new BangumiError('番剧数据加载失败，请稍后重试（无响应）', 'network');
}

/* ------------------------------------------------------------------ */
/* Browser preview transport                                           */
/* ------------------------------------------------------------------ */

interface PreviewRequest {
	method?: 'GET' | 'POST';
	/** Sent as the JSON body (only the `POST` search endpoint takes one). */
	body?: Record<string, unknown>;
	expect: PayloadCheck;
	/** Skip anything the browser would reuse for this request. */
	refresh?: boolean;
}

/** A manual refresh: skip the cached copy, store the fresh one. */
export interface RefreshOptions {
	refresh?: boolean;
}

/**
 * Development preview only. Outside Tauri there is no Rust HTTP client, so the
 * request goes through the SvelteKit proxy that exists during `bun run dev`.
 * The method and body are forwarded so the `POST` search endpoint works in the
 * preview too. Nothing here is reached by the desktop app, which is why there
 * is no cache on this path.
 */
async function previewJson(url: string, init: PreviewRequest): Promise<unknown> {
	const method = init.method ?? 'GET';
	const response = await fetch(`/api/proxy?url=${encodeURIComponent(url)}`, {
		method,
		headers: init.body ? { 'Content-Type': 'application/json' } : undefined,
		body: init.body ? JSON.stringify(init.body) : undefined,
		/* Nothing on this path keeps an answer, so the only copy a refresh has to
		   avoid is the browser's own HTTP cache. */
		cache: init.refresh ? 'no-store' : 'default'
	});

	if (!response.ok) {
		throw new BangumiError(`番剧数据加载失败，请稍后重试（HTTP ${response.status}）`, 'network');
	}

	const parsed: unknown = JSON.parse(await response.text());
	if (!init.expect(parsed)) {
		const path = new URL(url).pathname;
		throw new BangumiError(`番剧数据加载失败，请稍后重试（${path} 返回了意外的内容）`, 'payload');
	}
	return parsed;
}

const hasSubjectList: PayloadCheck = (data) => Array.isArray(asRecord(data)?.data);
const hasSubjectObject: PayloadCheck = (data) => asRecord(data) !== null && !Array.isArray(data);
const hasCalendar: PayloadCheck = (data) => {
	const record = asRecord(data);
	return (
		record !== null && WEEKDAY_LABELS.some((_, index) => Array.isArray(record[String(index + 1)]))
	);
};
/* The mirror answers a bare array, or the trending envelope when it is older. */
const hasMirrorList: PayloadCheck = (data) => Array.isArray(data) || hasSubjectList(data);

async function previewTrending(
	limit: number,
	offset: number,
	refresh = false
): Promise<BangumiSubject[]> {
	try {
		const data = await previewJson(`${TRENDING_URL}?type=2&limit=${limit}&offset=${offset}`, {
			expect: hasSubjectList,
			refresh
		});
		/* An empty page is a real answer (offset past the end), not a failure. */
		const subjects = subjectsOf(asRecord(data)?.data);
		if (subjects) return subjects;
	} catch (error) {
		console.warn('[Bangumi] trending unavailable, trying the mirror:', error);
	}

	const mirror = await previewJson(`${MIRROR_POPULAR_URL}?limit=${limit}&offset=${offset}`, {
		expect: hasMirrorList,
		refresh
	});
	const subjects = Array.isArray(mirror) ? subjectsOf(mirror) : subjectsOf(asRecord(mirror)?.data);
	if (!subjects) throw new BangumiError('番剧列表格式异常', 'payload');
	return subjects;
}

async function previewCalendar(
	refresh = false
): Promise<{ weekday: number; label: string; items: BangumiSubject[] }[]> {
	const data = await previewJson(CALENDAR_URL, { expect: hasCalendar, refresh });
	const record = asRecord(data);
	if (!record) throw new BangumiError('番剧放送表格式异常', 'payload');

	return WEEKDAY_LABELS.map((label, index) => {
		const weekday = index + 1;
		return {
			weekday,
			label,
			/* The response wraps each entry in `{ subject, watchers }`. */
			items: subjectsOf(asArray(record[String(weekday)]), weekday) ?? []
		};
	});
}

async function previewSearch(opts: {
	keyword?: string;
	sort?: BangumiSort;
	tag?: string;
	scoreMin?: number;
	year?: number;
	limit: number;
	offset: number;
	refresh?: boolean;
}): Promise<BangumiSubject[]> {
	const tag = opts.tag?.trim() ?? '';

	/* bgm.tv's own filter object. `rank` keeps unranked fan art out of the grid;
	   `rating` and `air_date` are only present when the UI asked for them. */
	const filter: Record<string, unknown> = {
		type: [2],
		rank: ['>0', '<=99999'],
		nsfw: false
	};
	if (tag) filter.tag = [tag];
	if (opts.scoreMin) filter.rating = [`>=${opts.scoreMin}`];
	if (opts.year) {
		filter.air_date = [`>=${opts.year}-01-01`, `<${opts.year + 1}-01-01`];
	}

	const body = {
		/* An empty keyword is how the browse mode is spelled: filters only. */
		keyword: opts.keyword ?? '',
		sort: opts.sort ?? 'heat',
		filter
	};

	const data = await previewJson(`${SEARCH_URL}?limit=${opts.limit}&offset=${opts.offset}`, {
		method: 'POST',
		body,
		expect: hasSubjectList,
		refresh: opts.refresh === true
	});
	const subjects = subjectsOf(asRecord(data)?.data);
	if (!subjects) throw new BangumiError('番剧搜索格式异常', 'payload');
	return subjects;
}

async function previewSubject(id: number, refresh = false): Promise<BangumiSubject> {
	const data = await previewJson(`${SUBJECT_URL}/${id}`, { expect: hasSubjectObject, refresh });

	const subject = normalizeSubject(data);
	if (!subject) throw new BangumiError('未找到该番剧', 'empty');
	return subject;
}

/* ------------------------------------------------------------------ */
/* Endpoints                                                           */
/* ------------------------------------------------------------------ */

/**
 * The trending grid. Rust asks `next.bgm.tv` first and falls back to the Kazumi
 * mirror, so the caller only ever sees one list or one typed failure.
 */
export async function getTrending(
	{ limit = 24, offset = 0 }: { limit?: number; offset?: number } = {},
	{ refresh = false }: RefreshOptions = {}
): Promise<BangumiSubject[]> {
	if (!isTauri()) return withRetries(() => previewTrending(limit, offset, refresh));
	return withRetries(() =>
		callRust<BangumiSubject[]>('bangumi_trending', { limit, offset, refresh })
	);
}

/** The weekly schedule, always seven rows, empty ones included. */
export async function getCalendar({ refresh = false }: RefreshOptions = {}): Promise<
	{ weekday: number; label: string; items: BangumiSubject[] }[]
> {
	if (!isTauri()) return withRetries(() => previewCalendar(refresh));
	return withRetries(() =>
		callRust<{ weekday: number; label: string; items: BangumiSubject[] }[]>('bangumi_calendar', {
			refresh
		})
	);
}

export async function searchSubjects(
	opts: {
		keyword?: string;
		sort?: BangumiSort;
		tag?: string;
		scoreMin?: number;
		year?: number;
		limit?: number;
		offset?: number;
	},
	{ refresh = false }: RefreshOptions = {}
): Promise<BangumiSubject[]> {
	const limit = opts.limit ?? 20;
	const offset = opts.offset ?? 0;
	const tag = opts.tag?.trim() ?? '';

	if (!isTauri()) {
		return withRetries(() => previewSearch({ ...opts, limit, offset, tag, refresh }));
	}

	/* `0` is how "no minimum" travels: the backend leaves a zero filter out of
	   the request body, exactly like the falsy check above. */
	const scoreMin = Math.max(0, Math.round(opts.scoreMin ?? 0));
	const year = Math.max(0, Math.round(opts.year ?? 0));

	return withRetries(() =>
		callRust<BangumiSubject[]>('bangumi_search', {
			keyword: opts.keyword ?? '',
			sort: opts.sort ?? 'heat',
			tag,
			scoreMin,
			year,
			limit,
			offset,
			refresh
		})
	);
}

/** One entry, for the detail sheet. */
export async function getSubject(
	id: number,
	{ refresh = false }: RefreshOptions = {}
): Promise<BangumiSubject> {
	if (!isTauri()) return withRetries(() => previewSubject(id, refresh));
	return withRetries(() => callRust<BangumiSubject>('bangumi_subject', { id, refresh }));
}
