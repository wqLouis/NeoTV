import {
	DOUBAN_NEW_SEARCH_API_BASE,
	DOUBAN_SEARCH_SUBJECTS_BASE,
	DOUBAN_CHART_TOP_LIST_BASE,
	DOUBAN_TAGS_BASE,
	DOUBAN_CHART_GENRE_IDS
} from './constants';
import { withDeadline } from './ipc';

export interface DoubanSubject {
	id: string;
	release_date?: string;
	title: string;
	cover: string;
	cover_url?: string;
	rate: string;
	score?: string;
	region?: string[];
	regions?: string[];
	types?: string[];
	director?: string[];
	actors?: string[];
	url?: string;
}

interface DoubanResponse {
	subjects?: DoubanSubject[];
	tags?: string[];
	data?: DoubanSubject[];
}

/* Two hours: these are chart listings, not live data. A ten-minute window
   meant the discover page re-fetched on almost every launch. */
const API_CACHE_MS = 2 * 60 * 60 * 1000;
/* Per-attempt budget and attempts. A silent IPC call is bounded by the first,
   so a page reaches its error state instead of loading forever. */
const ATTEMPT_TIMEOUT_MS = 12_000;
const ATTEMPTS = 2;
/* Rows the catalogue returns per page when no count is sent. The fallback asks
   for the same, so an offset means the same thing on either endpoint. */
const PAGE_SIZE = 20;
/* Only validated answers are cached, and only here. The Rust response cache is
   keyed on the URL alone and cannot tell a real answer from Douban's refusal
   envelope, so API traffic bypasses it (see `fetchDoubanData`). */
const CACHE_PREFIX = 'douban_api_cache_v2:';
const CACHE_MAX_ENTRIES = 40;

/** Douban refused the request, or answered with something else entirely. */
export class DoubanError extends Error {
	constructor(message: string) {
		super(message);
		this.name = 'DoubanError';
	}
}

/** Answers arrive as `{ timestamp, data }` under a per-URL key. */
interface CacheEntry {
	timestamp: number;
	data: unknown;
}

function cacheGet(url: string): unknown | undefined {
	if (typeof localStorage === 'undefined') return undefined;
	try {
		const raw = localStorage.getItem(CACHE_PREFIX + url);
		if (!raw) return undefined;
		const entry = JSON.parse(raw) as CacheEntry;
		if (typeof entry?.timestamp !== 'number' || Date.now() - entry.timestamp >= API_CACHE_MS) {
			localStorage.removeItem(CACHE_PREFIX + url);
			return undefined;
		}
		return entry.data;
	} catch {
		return undefined;
	}
}

function cacheSet(url: string, data: unknown): void {
	if (typeof localStorage === 'undefined') return;
	try {
		localStorage.setItem(CACHE_PREFIX + url, JSON.stringify({ timestamp: Date.now(), data }));
		pruneCache();
	} catch (error) {
		console.warn('[Douban] Failed to cache response:', error);
	}
}

/** Drops expired answers, then the oldest ones once the cap is exceeded. */
function pruneCache(): void {
	/* Snapshot first: `removeItem` shifts the indices under a live loop. */
	const keys: string[] = [];
	for (let index = 0; index < localStorage.length; index++) {
		const key = localStorage.key(index);
		if (key?.startsWith(CACHE_PREFIX)) keys.push(key);
	}

	const live: { key: string; timestamp: number }[] = [];
	for (const key of keys) {
		try {
			const entry = JSON.parse(localStorage.getItem(key) ?? '') as CacheEntry;
			if (typeof entry?.timestamp !== 'number' || Date.now() - entry.timestamp >= API_CACHE_MS) {
				localStorage.removeItem(key);
				continue;
			}
			live.push({ key, timestamp: entry.timestamp });
		} catch {
			localStorage.removeItem(key);
		}
	}

	live.sort((left, right) => left.timestamp - right.timestamp);
	for (const entry of live.slice(0, Math.max(0, live.length - CACHE_MAX_ENTRIES))) {
		localStorage.removeItem(entry.key);
	}
}

/**
 * Douban refuses a request with an HTTP `200` carrying `{"r":1,"msg":
 * "检测到有异常请求从您的IP发出，请登录再试!"}`. A `2xx` is therefore not proof of an
 * answer, and one stored in the cache would keep the catalogue empty long after
 * the block lifted.
 */
function refusal(data: unknown): string | null {
	if (!data || typeof data !== 'object' || !('r' in data)) return null;
	const code = Number((data as { r?: unknown }).r);
	if (!Number.isFinite(code) || code === 0) return null;
	const message = (data as { msg?: unknown }).msg;
	return typeof message === 'string' && message.trim() ? message : 'Douban refused the request';
}

/** Whether a payload carries what its endpoint promises. */
type PayloadCheck = (data: unknown) => boolean;

const hasSubjects: PayloadCheck = (data) =>
	Array.isArray(data) ||
	Array.isArray((data as DoubanResponse | undefined)?.subjects) ||
	Array.isArray((data as DoubanResponse | undefined)?.data);

const hasTags: PayloadCheck = (data) => Array.isArray((data as DoubanResponse | undefined)?.tags);

/**
 * `new_search_subjects` answers with `{ data }`, `search_subjects` with
 * `{ subjects }`, `chart/top_list` with a bare array. Normalise the three here so
 * callers do not each carry the quirk.
 */
function subjectsOf(data: unknown): DoubanSubject[] {
	if (Array.isArray(data)) return data as DoubanSubject[];
	const envelope = data as DoubanResponse | undefined;
	return envelope?.subjects ?? envelope?.data ?? [];
}

/**
 * Browser-only fallback: outside Tauri there is no Rust HTTP client, so route the
 * request through the SvelteKit proxy that exists during `bun run dev`. Keeps the
 * UI inspectable in a browser without changing the shipped app's data path.
 */
async function devProxyResult(
	url: string,
	refresh = false
): Promise<{ status: number; body: string }> {
	/* `no-store` keeps a manual refresh from being answered by the browser's own
	   HTTP cache, which sits in front of the proxy during `bun run dev`. */
	const response = await fetch(`/api/proxy?url=${encodeURIComponent(url)}`, {
		cache: refresh ? 'no-store' : 'default'
	});
	return { status: response.status, body: await response.text() };
}

/**
 * One validated answer, from the cache or the network.
 *
 * `refresh` skips the *read* of the local cache and nothing else: the fresh
 * answer is stored again, so the next launch — and every other screen — is warm.
 * The TTL and the refusal handling are the same either way.
 */
async function fetchDoubanData<T = DoubanResponse>(
	url: string,
	expect: PayloadCheck,
	{ refresh = false }: { refresh?: boolean } = {}
): Promise<T> {
	if (!refresh) {
		const cached = cacheGet(url);
		if (cached !== undefined) return cached as T;
	}

	const headers = {
		'User-Agent':
			'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0.0.0 Safari/537.36',
		Referer: 'https://movie.douban.com/',
		Accept: 'application/json',
		'Accept-Language': 'zh-CN,zh;q=0.9'
	};

	let lastError = '';

	for (let attempt = 0; attempt < ATTEMPTS; attempt++) {
		try {
			const { invoke, isTauri } = await import('@tauri-apps/api/core');
			const request = isTauri()
				? invoke<{ status: number; body: string }>('make_http_request', {
						options: {
							url,
							method: 'GET',
							headers,
							timeout_secs: ATTEMPT_TIMEOUT_MS / 1000,
							/* The caller validates the payload, so the backend must not
							   store a body it cannot judge (a refusal is a 200). */
							cache: false
						}
					})
				: devProxyResult(url, refresh);
			const result = await withDeadline(request, ATTEMPT_TIMEOUT_MS + 3_000);

			if (result.status < 200 || result.status >= 300) {
				lastError = `HTTP ${result.status}`;
			} else {
				const parsed: unknown = JSON.parse(result.body);
				const refused = refusal(parsed);
				if (refused) {
					lastError = refused;
				} else if (!expect(parsed)) {
					lastError = `unexpected payload from ${new URL(url).pathname}`;
				} else {
					cacheSet(url, parsed);
					return parsed as T;
				}
			}
		} catch (error) {
			lastError = error instanceof Error ? error.message : String(error);
		}
		if (attempt < ATTEMPTS - 1) await new Promise((r) => setTimeout(r, 400 * (attempt + 1)));
	}

	console.warn(`[Douban] ${url} unavailable: ${lastError || 'no response'}`);
	throw new DoubanError(lastError || 'Douban did not answer');
}

export async function fetchDoubanChart(
	genreName: string,
	{
		start = 0,
		limit = 20,
		refresh = false
	}: { start?: number; limit?: number; refresh?: boolean } = {}
): Promise<DoubanSubject[]> {
	const genreId = DOUBAN_CHART_GENRE_IDS[genreName];
	if (!genreId) return [];

	const url = `${DOUBAN_CHART_TOP_LIST_BASE}?type=${genreId}&interval_id=100:90&action=&start=${start}&limit=${limit}`;
	try {
		return subjectsOf(await fetchDoubanData(url, hasSubjects, { refresh })).map(normalizeSubject);
	} catch {
		return [];
	}
}

export async function fetchDoubanTags(
	type: 'movie' | 'tv' = 'movie',
	{ refresh = false }: { refresh?: boolean } = {}
): Promise<string[]> {
	try {
		const data = await fetchDoubanData<DoubanResponse>(
			`${DOUBAN_TAGS_BASE}?type=${type}`,
			hasTags,
			{ refresh }
		);
		return data.tags ?? [];
	} catch {
		return [];
	}
}

/**
 * The list endpoints disagree on field names (`directors`/`casts` vs
 * `director`/`actors`, `regions` vs `region`). Normalise once so cards and the
 * detail sheet can read a single shape.
 */
function normalizeSubject(item: DoubanSubject): DoubanSubject {
	const raw = item as unknown as Record<string, unknown>;
	const list = (value: unknown): string[] | undefined =>
		Array.isArray(value) && value.length > 0
			? value.filter((entry): entry is string => typeof entry === 'string')
			: undefined;

	return {
		...item,
		cover: item.cover || item.cover_url || '',
		cover_url: item.cover_url || item.cover || '',
		rate: item.rate || item.score || '',
		director: list(raw.directors) ?? item.director,
		actors: list(raw.casts) ?? item.actors,
		types: list(raw.genres) ?? item.types,
		regions: list(raw.regions) ?? item.regions,
		release_date: typeof raw.release_date === 'string' ? raw.release_date : item.release_date
	};
}

/**
 * `new_search_subjects` is the movie catalogue: it ignores `type=tv` and always
 * answers with films. TV listings come from `searchSubjects` (below) instead,
 * which is why callers must branch on kind rather than trusting this endpoint's
 * `type` parameter.
 *
 * It is also the endpoint Douban now guards: on a busy or shared address it
 * answers `200 {"r":1,"msg":"检测到有异常请求…"}` instead of rows (see
 * `fetchDoubanData`). The catalogue endpoint below is still served, but knows
 * only a single `tag`, so the fallback ranks the filters and drops the rest —
 * a degraded grid instead of an error screen.
 */
export async function searchDouban(params: {
	sort?: string;
	range?: string;
	tags?: string;
	start?: number;
	genres?: string;
	countries?: string;
	type?: 'movie' | 'tv';
	/** Skip the cache read; the fresh answer is still stored. */
	refresh?: boolean;
}): Promise<DoubanSubject[]> {
	const refresh = params.refresh === true;
	if (Date.now() >= catalogueDownUntil) {
		const query = new URLSearchParams();
		if (params.sort) query.set('sort', params.sort);
		if (params.range) query.set('range', params.range);
		const typeTag = params.type === 'tv' ? '电视剧' : params.type === 'movie' ? '电影' : '';
		const combinedTags = [typeTag, params.tags].filter(Boolean).join(',');
		if (combinedTags) query.set('tags', combinedTags);
		if (params.start) query.set('start', String(params.start));
		if (params.genres) query.set('genres', params.genres);
		if (params.countries) query.set('countries', params.countries);
		if (params.type) query.set('type', params.type);

		try {
			const data = await fetchDoubanData<DoubanResponse>(
				`${DOUBAN_NEW_SEARCH_API_BASE}?${query}`,
				hasSubjects,
				{ refresh }
			);
			return subjectsOf(data).map(normalizeSubject);
		} catch (error) {
			catalogueDownUntil = Date.now() + CATALOGUE_RETRY_MS;
			noteDegraded(error);
		}
	}

	const data = await fetchDoubanData<DoubanResponse>(fallbackUrl(params), hasSubjects, { refresh });
	return subjectsOf(data).map(normalizeSubject);
}

/* A refusal covers the whole address for minutes at a time, so one probe per
   filter is enough: later pages of the same browse go straight to the fallback. */
const CATALOGUE_RETRY_MS = 2 * 60 * 1000;
let catalogueDownUntil = 0;
let degradationNoticed = false;

function noteDegraded(error: unknown): void {
	if (degradationNoticed) return;
	degradationNoticed = true;
	console.warn('[Douban] 目录接口被限流，改用标签浏览（筛选会降级）:', error);
}

/**
 * The fallback query. `search_subjects` takes one `tag` and no score range, so
 * the requested filters are ranked and everything past the first is dropped:
 *
 * - a country tag comes first: Douban lists every region the UI offers
 * - then the genre tag
 * - then 豆瓣高分, when the score floor is 8 or better
 * - then 热门
 *
 * `recommend` is ignored for genre tags (it answers with no rows at all), so a
 * genre browse keeps the `time` order instead.
 */
function fallbackUrl(params: {
	sort?: string;
	range?: string;
	genres?: string;
	countries?: string;
	start?: number;
	type?: 'movie' | 'tv';
}): string {
	const genre = params.genres && params.genres in DOUBAN_CHART_GENRE_IDS ? params.genres : '';
	const floor = Number((params.range ?? '').split(',')[0]);
	const highScore = Number.isFinite(floor) && floor >= 8;
	const tag = params.countries || genre || (highScore ? '豆瓣高分' : '热门');
	const sort =
		params.sort === 'S'
			? 'rank'
			: params.sort === 'R'
				? 'time'
				: genre && !params.countries
					? 'time'
					: 'recommend';

	const query = new URLSearchParams({
		type: params.type ?? 'movie',
		tag,
		sort,
		page_limit: String(PAGE_SIZE),
		page_start: String(params.start ?? 0)
	});

	return `${DOUBAN_SEARCH_SUBJECTS_BASE}?${query}`;
}

export async function searchSubjects(params: {
	type: 'movie' | 'tv';
	tag: string;
	sort: 'recommend' | 'time' | 'rank';
	page_limit?: number;
	page_start?: number;
	/** Skip the cache read and store the fresh answer (manual refresh). */
	refresh?: boolean;
}): Promise<DoubanSubject[]> {
	const query = new URLSearchParams({
		type: params.type,
		tag: params.tag,
		sort: params.sort,
		page_limit: String(params.page_limit ?? 20),
		page_start: String(params.page_start ?? 0)
	});

	const data = await fetchDoubanData<DoubanResponse>(
		`${DOUBAN_SEARCH_SUBJECTS_BASE}?${query}`,
		hasSubjects,
		{ refresh: params.refresh === true }
	);
	const subjects = subjectsOf(data);

	return subjects.map((item) => {
		const raw = item as unknown as Record<string, unknown>;
		return {
			id: item.id || item.url?.split('/subject/')[1]?.replace('/', '') || '',
			title: item.title || '',
			cover: item.cover || item.cover_url || '',
			cover_url: item.cover_url || item.cover || '',
			rate: item.rate || item.score || '',
			score: item.score || item.rate || '',
			region: (raw.regions as string[]) || item.region || [],
			regions: (raw.regions as string[]) || item.region || [],
			types: item.types?.length ? item.types : [params.tag],
			director: (raw.directors as string[]) || [],
			actors: (raw.casts as string[]) || [],
			url: item.url || ''
		};
	});
}

export async function fetchDoubanTVByTag(
	tag: string,
	{
		sort,
		page_limit = 20,
		page_start = 0,
		refresh = false
	}: { sort?: string; page_limit?: number; page_start?: number; refresh?: boolean } = {}
): Promise<DoubanSubject[]> {
	const query = new URLSearchParams({
		type: 'tv',
		tag,
		page_limit: String(page_limit),
		page_start: String(page_start)
	});
	if (sort) query.set('sort', sort);

	const data = await fetchDoubanData<DoubanResponse>(
		`${DOUBAN_SEARCH_SUBJECTS_BASE}?${query}`,
		hasSubjects,
		{ refresh }
	);
	const subjects = subjectsOf(data);

	return subjects.map((item) => {
		const raw = item as unknown as Record<string, unknown>;
		return {
			id: item.id || item.url?.split('/subject/')[1]?.replace('/', '') || '',
			title: item.title || '',
			cover: item.cover || item.cover_url || '',
			cover_url: item.cover_url || item.cover || '',
			rate: item.rate || item.score || '',
			score: item.score || item.rate || '',
			region: item.regions || item.region || [],
			regions: item.regions || item.region || [],
			types: item.types?.length ? item.types : [tag],
			director: (raw.directors as string[]) || [],
			actors: (raw.casts as string[]) || [],
			url: item.url || ''
		};
	});
}

/** Extra subject detail (year, genres, region, runtime, hot comment). */
export interface DoubanAbstract {
	id: string;
	title: string;
	year: string;
	types: string[];
	regions: string[];
	duration: string;
	directors: string[];
	actors: string[];
	rate: string;
	quote: { content: string; author: string } | null;
}

/**
 * `subject_abstract` is the only detail endpoint Douban still serves without a
 * key: it carries the metadata the list APIs omit. Absent = degrade quietly.
 */
export async function fetchSubjectAbstract(
	id: string,
	{ refresh = false }: { refresh?: boolean } = {}
): Promise<DoubanAbstract | null> {
	type AbstractResponse = {
		r?: number | string;
		subject?: Record<string, unknown> & { short_comment?: { content?: string; author?: string } };
	};

	let data: AbstractResponse;
	try {
		data = await fetchDoubanData<AbstractResponse>(
			`https://movie.douban.com/j/subject_abstract?subject_id=${encodeURIComponent(id)}`,
			(payload) => Number((payload as AbstractResponse | undefined)?.r) === 0,
			{ refresh }
		);
	} catch {
		return null;
	}

	const subject = data?.subject;
	if (!subject || data?.r !== 0) return null;

	const strings = (value: unknown): string[] =>
		Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];
	const text = (value: unknown): string => (typeof value === 'string' ? value : '');

	const comment = subject.short_comment;
	const quote =
		text(comment?.content).trim().length > 0
			? { content: text(comment?.content).trim(), author: text(comment?.author).trim() }
			: null;

	return {
		id,
		/* Douban pads the title with an invisible LRM before the year. */
		title: text(subject.title)
			.replace(/[\u200e\u200f]/g, '')
			.trim(),
		year: text(subject.release_year),
		types: strings(subject.types),
		regions: strings(subject.region ? [subject.region] : []),
		duration: text(subject.duration),
		directors: strings(subject.directors),
		actors: strings(subject.actors),
		rate: text(subject.rate),
		quote
	};
}
