import {
	DOUBAN_NEW_SEARCH_API_BASE,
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

const API_CACHE_MS = 10 * 60 * 1000;
/* Per-attempt budget and attempts. A silent IPC call is bounded by the first,
   so a page reaches its error state instead of loading forever. */
const ATTEMPT_TIMEOUT_MS = 12_000;
const ATTEMPTS = 2;

/**
 * Browser-only fallback: outside Tauri there is no Rust HTTP client, so route the
 * request through the SvelteKit proxy that exists during `bun run dev`. Keeps the
 * UI inspectable in a browser without changing the shipped app's data path.
 */
async function devProxyResult(url: string): Promise<{ status: number; body: string }> {
	const response = await fetch(`/api/proxy?url=${encodeURIComponent(url)}`);
	return { status: response.status, body: await response.text() };
}

async function fetchDoubanData<T = DoubanResponse>(url: string): Promise<T> {
	const cacheKey = `douban_api_cache_${url}`;

	if (typeof sessionStorage !== 'undefined') {
		try {
			const cached = JSON.parse(sessionStorage.getItem(cacheKey) || '{}');
			if (cached?.timestamp && Date.now() - cached.timestamp < API_CACHE_MS) {
				return cached.data as T;
			}
		} catch {
			sessionStorage.removeItem(cacheKey);
		}
	}

	const headers = {
		'User-Agent':
			'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0.0.0 Safari/537.36',
		Referer: 'https://movie.douban.com/',
		Accept: 'application/json',
		'Accept-Language': 'zh-CN,zh;q=0.9'
	};

	for (let attempt = 0; attempt < ATTEMPTS; attempt++) {
		try {
			const { invoke, isTauri } = await import('@tauri-apps/api/core');
			const request = isTauri()
				? invoke<{ status: number; body: string }>('make_http_request', {
						options: { url, method: 'GET', headers, timeout_secs: ATTEMPT_TIMEOUT_MS / 1000 }
					})
				: devProxyResult(url);
			const result = await withDeadline(request, ATTEMPT_TIMEOUT_MS + 3_000);

			if (result.status >= 200 && result.status < 300) {
				const jsonData = JSON.parse(result.body);
				if (url.startsWith(DOUBAN_NEW_SEARCH_API_BASE) && jsonData.data?.length) {
					jsonData.subjects = jsonData.data;
				}
				if (typeof sessionStorage !== 'undefined') {
					try {
						sessionStorage.setItem(
							cacheKey,
							JSON.stringify({ timestamp: Date.now(), data: jsonData })
						);
					} catch (error) {
						console.warn('[Douban] Failed to cache response:', error);
					}
				}
				return jsonData as T;
			}
		} catch (error) {
			console.warn('[Douban] Request attempt failed:', error);
		}
		if (attempt < ATTEMPTS - 1) await new Promise((r) => setTimeout(r, 400 * (attempt + 1)));
	}

	return { subjects: [] } as T;
}

export async function fetchDoubanChart(
	genreName: string,
	{ start = 0, limit = 20 }: { start?: number; limit?: number } = {}
): Promise<DoubanSubject[]> {
	const genreId = DOUBAN_CHART_GENRE_IDS[genreName];
	if (!genreId) return [];

	const url = `${DOUBAN_CHART_TOP_LIST_BASE}?type=${genreId}&interval_id=100:90&action=&start=${start}&limit=${limit}`;
	const data = await fetchDoubanData(url);

	const result = Array.isArray(data) ? data : data.subjects || [];
	return result.map(normalizeSubject);
}

export async function fetchDoubanTags(type: 'movie' | 'tv' = 'movie'): Promise<string[]> {
	const data = await fetchDoubanData(`${DOUBAN_TAGS_BASE}?type=${type}`);
	return data.tags || [];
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
 */
export async function searchDouban(params: {
	sort?: string;
	range?: string;
	tags?: string;
	start?: number;
	genres?: string;
	countries?: string;
	type?: 'movie' | 'tv';
}): Promise<DoubanSubject[]> {
	const query = new URLSearchParams();
	if (params.sort) query.set('sort', params.sort);
	if (params.range) query.set('range', params.range);
	if (params.tags) query.set('tags', params.tags);
	if (params.start) query.set('start', String(params.start));
	if (params.genres) query.set('genres', params.genres);
	if (params.countries) query.set('countries', params.countries);
	if (params.type) query.set('type', params.type);

	const data = await fetchDoubanData(`${DOUBAN_NEW_SEARCH_API_BASE}?${query}`);
	return (data.subjects || []).map(normalizeSubject);
}

export async function searchSubjects(params: {
	type: 'movie' | 'tv';
	tag: string;
	sort: 'recommend' | 'time' | 'rank';
	page_limit?: number;
	page_start?: number;
}): Promise<DoubanSubject[]> {
	const query = new URLSearchParams({
		type: params.type,
		tag: params.tag,
		sort: params.sort,
		page_limit: String(params.page_limit ?? 20),
		page_start: String(params.page_start ?? 0)
	});

	const data = await fetchDoubanData(`https://movie.douban.com/j/search_subjects?${query}`);
	const subjects: DoubanSubject[] = data?.subjects || [];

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
		page_start = 0
	}: { sort?: string; page_limit?: number; page_start?: number } = {}
): Promise<DoubanSubject[]> {
	const query = new URLSearchParams({
		type: 'tv',
		tag,
		page_limit: String(page_limit),
		page_start: String(page_start)
	});
	if (sort) query.set('sort', sort);

	const data = await fetchDoubanData(`https://movie.douban.com/j/search_subjects?${query}`);
	const subjects: DoubanSubject[] = data?.subjects || [];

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
export async function fetchSubjectAbstract(id: string): Promise<DoubanAbstract | null> {
	const data = await fetchDoubanData<{
		r?: number | string;
		subject?: Record<string, unknown> & { short_comment?: { content?: string; author?: string } };
	}>(`https://movie.douban.com/j/subject_abstract?subject_id=${encodeURIComponent(id)}`);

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
