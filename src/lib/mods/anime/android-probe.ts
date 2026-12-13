/**
 * Episode probing on Android.
 *
 * A 番剧 play page names its stream only after its own player bootstrap has
 * run, so the desktop backend opens a hidden webview and sniffs the requests it
 * makes (src-tauri/src/mods/anime/probe.rs). A phone has a single WebView and
 * Tauri owns it, so on Android the same sniff runs in the host: `MainActivity`
 * loads the page in an offscreen WebView, watches its requests and injects a
 * sniffer for the playlists a player builds in JavaScript, then reports the
 * first `.m3u8`/`.mp4` it finds.
 *
 * A `@JavascriptInterface` call cannot return a promise, so every probe carries
 * an incrementing id and the host answers through the global
 * `window.__neotvProbeResult(id, url, error)` registered here. The host's own
 * budget is 25 s; the JS deadline below is slightly longer, so the host's
 * clearer message wins whenever it can answer at all. Both detection paths —
 * the intercepted request and the injected sniffer — settle the same promise.
 */

interface AndroidProbeHost {
	probeMedia(id: string, url: string, userAgent: string, referer: string): void;
}

interface ProbeResultWindow {
	__neotvProbeResult?: (id: string, url: string | null, error: string | null) => void;
}

/** Must stay above the host's 25 s budget (PROBE_TIMEOUT_MS in MainActivity.kt). */
const DEFAULT_TIMEOUT_MS = 30_000;

const BRIDGE_MISSING = '当前环境不支持网页解析，请在桌面应用中使用';

function host(): AndroidProbeHost | null {
	if (typeof window === 'undefined') return null;
	const candidate = (window as unknown as { NeoTVAndroid?: Partial<AndroidProbeHost> })
		.NeoTVAndroid;
	if (!candidate || typeof candidate.probeMedia !== 'function') return null;
	return candidate as AndroidProbeHost;
}

/** True on the Android app, where the host can run the offscreen sniffer. */
export function isAndroidProbeAvailable(): boolean {
	return host() !== null;
}

interface PendingProbe {
	resolve: (url: string) => void;
	reject: (error: Error) => void;
	timer: ReturnType<typeof setTimeout>;
}

/* Ids only have to be unique inside this document; the host echoes them back. */
let sequence = 0;
let pending: Map<string, PendingProbe> | null = null;

/**
 * Install the host's callback once and return the sink table.
 *
 * The host calls back on the UI thread after an `evaluateJavascript`, so the
 * work here stays to a map lookup and settling one promise.
 */
function sinks(): Map<string, PendingProbe> {
	if (pending) return pending;
	const live = new Map<string, PendingProbe>();
	pending = live;
	(window as unknown as ProbeResultWindow).__neotvProbeResult = (id, url, error) => {
		const key = String(id);
		const sink = live.get(key);
		/* Already settled (a timeout raced the host), or a probe from before a
		   reload whose promise is gone. */
		if (!sink) return;
		live.delete(key);
		clearTimeout(sink.timer);
		if (url) sink.resolve(url);
		else sink.reject(new Error(error || '没能解析出播放地址'));
	};
	return live;
}

/**
 * Resolve one episode through the Android host's offscreen WebView.
 *
 * Resolves with the playlist/video URL and rejects with a message meant for the
 * player's error card. Rejects immediately — rather than hanging — where there
 * is no bridge (browser preview, desktop, an older APK).
 */
export function probeMediaOnAndroid(opts: {
	url: string;
	userAgent: string;
	referer: string;
	timeoutMs?: number;
}): Promise<string> {
	const bridge = host();
	if (!bridge) return Promise.reject(new Error(BRIDGE_MISSING));

	const live = sinks();
	const id = String(++sequence);
	const timeout = opts.timeoutMs && opts.timeoutMs > 0 ? opts.timeoutMs : DEFAULT_TIMEOUT_MS;

	return new Promise<string>((resolve, reject) => {
		const timer = setTimeout(() => {
			live.delete(id);
			reject(
				new Error(`解析超时：${Math.round(timeout / 1000)} 秒内没有找到视频流，可以重试或换个线路`)
			);
		}, timeout);

		live.set(id, { resolve, reject, timer });

		try {
			bridge.probeMedia(id, opts.url, opts.userAgent ?? '', opts.referer ?? '');
		} catch (error) {
			clearTimeout(timer);
			live.delete(id);
			console.warn('[AnimeProbe] host could not start the probe:', error);
			reject(new Error('解析没能启动，请重试'));
		}
	});
}
