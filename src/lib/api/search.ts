import { API_SITES, API_CONFIG, type ApiSite } from './constants';
import { withDeadline } from './ipc';

export interface SearchResult {
	vod_id: string;
	vod_name: string;
	vod_pic: string;
	type_name: string;
	vod_year: string;
	vod_remarks: string;
	vod_content?: string;
	source_name: string;
	source_code: string;
}

export interface VideoDetail {
	list: {
		vod_id: string;
		vod_name: string;
		vod_pic: string;
		type_name: string;
		vod_year: string;
		vod_remarks: string;
		vod_content: string;
		vod_play_url: string;
	}[];
}

const pendingSearches = new Map<string, Promise<SearchResult[]>>();

function getSearchKey(
	query: string,
	selectedApis: string[],
	customApis: ApiSite[],
	yellowFilterEnabled: boolean,
	commentaryFilterEnabled: boolean
): string {
	return JSON.stringify({
		query,
		selectedApis,
		customApis,
		yellowFilterEnabled,
		commentaryFilterEnabled
	});
}

async function fetchFromApi(
	url: string,
	timeout = 8000
): Promise<{ status: number; body: string }> {
	const headers = {
		'User-Agent': 'Mozilla/5.0 Chrome/122.0.0.0 Safari/537.36',
		Accept: 'application/json'
	};

	try {
		const { invoke, isTauri } = await import('@tauri-apps/api/core');
		if (!isTauri()) {
			// Browser preview: the SvelteKit proxy stands in for the Rust HTTP client.
			const response = await fetch(`/api/proxy?url=${encodeURIComponent(url)}`);
			return { status: response.status, body: await response.text() };
		}
		const result = await withDeadline(
			invoke<{ status: number; body: string }>('make_http_request', {
				options: { url, method: 'GET', headers, timeout_secs: timeout / 1000 }
			}),
			timeout + 3_000
		);
		return result;
	} catch {
		return { status: 500, body: 'Tauri invoke failed' };
	}
}

function toSearchResult(
	item: Record<string, unknown>,
	apiName: string,
	apiKey: string
): SearchResult {
	// Remote sources use the AppleCMS shape; trust it at the boundary and add
	// the local source metadata.
	return {
		...(item as unknown as SearchResult),
		source_name: apiName,
		source_code: apiKey
	};
}

async function searchSingleSource(
	query: string,
	apiKey: string,
	customApi?: ApiSite
): Promise<SearchResult[]> {
	let apiBaseUrl: string;
	let apiName: string;

	if (apiKey.startsWith('custom_') && customApi) {
		apiBaseUrl = customApi.api;
		apiName = customApi.name;
	} else {
		const site = API_SITES[apiKey];
		if (!site) return [];
		apiBaseUrl = site.api;
		apiName = site.name;
	}

	const searchUrl = apiBaseUrl + API_CONFIG.search.path + encodeURIComponent(query);
	const result = await fetchFromApi(searchUrl);
	if (result.status < 200 || result.status >= 300) return [];

	try {
		const data = JSON.parse(result.body);
		if (!data?.list?.length) return [];

		const firstPageSize = data.list.length;
		const reportedPages = Number(data.pagecount) || 1;
		const lastPage = Math.min(reportedPages, API_CONFIG.search.maxPages);

		let results: SearchResult[] = data.list.map((item: Record<string, unknown>) =>
			toSearchResult(item, apiName, apiKey)
		);

		for (let page = 2; page <= lastPage; page++) {
			const pageUrl =
				apiBaseUrl +
				API_CONFIG.search.pagePath
					.replace('{query}', encodeURIComponent(query))
					.replace('{page}', String(page));

			const pageResult = await fetchFromApi(pageUrl);
			if (pageResult.status < 200 || pageResult.status >= 300) break;

			let pageData: { list?: Record<string, unknown>[]; pagecount?: number };
			try {
				pageData = JSON.parse(pageResult.body);
			} catch (error) {
				console.warn(`[Search] Failed to parse results from ${apiKey}:`, error);
				break;
			}

			const pageItems = pageData?.list ?? [];
			if (pageItems.length === 0) break;

			results = results.concat(pageItems.map((item) => toSearchResult(item, apiName, apiKey)));

			// A partial final page means there is nothing left to fetch.
			if (pageItems.length < firstPageSize) break;
		}

		return results;
	} catch {
		return [];
	}
}

export async function search(
	query: string,
	selectedApis: string[],
	customApis: ApiSite[],
	yellowFilterEnabled: boolean,
	commentaryFilterEnabled: boolean = false
): Promise<SearchResult[]> {
	if (!query.trim() && selectedApis.length === 0) return [];

	const cacheKey = getSearchKey(
		query,
		selectedApis,
		customApis,
		yellowFilterEnabled,
		commentaryFilterEnabled
	);

	if (pendingSearches.has(cacheKey)) {
		return pendingSearches.get(cacheKey)!;
	}

	const searchPromise = (async () => {
		try {
			const results = await Promise.all(
				selectedApis.map((apiKey) => {
					const customApi = apiKey.startsWith('custom_')
						? customApis[parseInt(apiKey.replace('custom_', ''), 10)]
						: undefined;
					return searchSingleSource(query, apiKey, customApi);
				})
			);

			let allResults = results.flat();

			if (yellowFilterEnabled) {
				const { YELLOW_FILTER_BANNED } = await import('./constants');
				allResults = allResults.filter((item) => {
					const typeName = item.type_name || '';
					return !YELLOW_FILTER_BANNED.some((keyword) => typeName.includes(keyword));
				});
			}

			if (commentaryFilterEnabled) {
				allResults = allResults.filter((item) => {
					const remarks = item.vod_remarks || '';
					const typeName = item.type_name || '';
					return !remarks.includes('解说') && !typeName.includes('解说');
				});
			}

			return allResults;
		} finally {
			pendingSearches.delete(cacheKey);
		}
	})();

	pendingSearches.set(cacheKey, searchPromise);
	return searchPromise;
}

export async function getVideoDetail(
	id: string,
	sourceCode: string,
	customApiUrl?: string
): Promise<VideoDetail | null> {
	let apiBaseUrl: string;

	if (sourceCode === 'custom' && customApiUrl) {
		apiBaseUrl = customApiUrl;
	} else {
		const site = API_SITES[sourceCode];
		if (!site) return null;
		apiBaseUrl = site.detail || site.api;
	}

	const detailUrl = apiBaseUrl + API_CONFIG.detail.path + encodeURIComponent(id);
	const result = await fetchFromApi(detailUrl);
	if (result.status < 200 || result.status >= 300) return null;

	try {
		return JSON.parse(result.body);
	} catch {
		return null;
	}
}

export function parsePlayUrl(vodPlayUrl: string): { episode: string; url: string }[] {
	if (!vodPlayUrl) return [];
	return vodPlayUrl.split('#').reduce<{ episode: string; url: string }[]>((eps, source) => {
		const parts = source.split('$');
		if (parts.length >= 2) {
			eps.push({ episode: parts[0], url: parts.slice(1).join('$') });
		}
		return eps;
	}, []);
}
