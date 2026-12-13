package com.neotv.app

import android.app.Activity
import android.graphics.Bitmap
import android.os.Build
import android.util.Log
import android.view.Gravity
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject
import app.tauri.plugin.PluginManager
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.Charset
import java.util.concurrent.atomic.AtomicInteger

/**
 * The offscreen `WebView` the Android media probe runs in: a host, nothing else.
 *
 * The sniffer itself is Rust's (`src-tauri/src/mods/anime/probe_mobile.rs`): the
 * scripts to inject, the URL policy, the ad blocklist and the 25 s budget all
 * live there, exactly as they do for the desktop probe. This class only does
 * what Rust cannot reach from the JVM side of the bridge:
 *
 * 1. owns one `WebView` for the whole app session and reuses it, because
 *    building a Chromium instance per episode is most of a probe's latency
 *    (Kazumi's `WebViewVideoSourceService` reuses its view the same way);
 * 2. splices the injected scripts into the HTML it serves through
 *    [WebViewClient.shouldInterceptRequest], which is the only way to run page
 *    hooks at document start — an `evaluateJavascript` from `onPageStarted`
 *    usually lands in the `about:blank` document that is about to be replaced;
 * 3. forwards every candidate it sees, tagged with the probe token, and applies
 *    no URL policy of its own beyond `http(s)` and "not `about:blank`".
 *
 * Nothing is cached between probes: [start] replaces the session, [stop] blanks
 * the page, and a report that arrives after either is dropped by token rather
 * than by view identity — the view outlives every probe.
 */
internal class AnimeProbeHost(private val activity: Activity) {

	/**
	 * One probe.
	 *
	 * Everything mutable here is either UI-thread-only or atomic, because
	 * [WebViewClient.shouldInterceptRequest] runs on a WebView worker thread and
	 * reads this snapshot without locking the probe state.
	 */
	private class Session(
		val token: String,
		val scripts: List<String>,
		val channel: Channel
	) {
		/** Documents rewritten for this probe; bounded so a link farm cannot spin. */
		val rewrites = AtomicInteger()

		/** Candidates forwarded for this probe, to keep the bridge quiet. */
		val forwarded = AtomicInteger()
	}

	private var view: WebView? = null

	/* Read from WebView worker threads; written on the UI thread. */
	@Volatile
	private var session: Session? = null

	@Volatile
	private var headers: Map<String, String> = emptyMap()

	/** Script lines the page asked to log, capped so one page cannot flood logcat. */
	private val logged = AtomicInteger()

	/**
	 * Starts a probe. Returns null when the page is loading, or the message Rust
	 * should fail the probe with. Must be called on the UI thread.
	 */
	fun start(
		token: String,
		url: String,
		userAgent: String,
		referer: String,
		scripts: List<String>,
		channel: Channel
	): String? {
		if (!url.startsWith("http://", ignoreCase = true) &&
			!url.startsWith("https://", ignoreCase = true)
		) {
			return "剧集地址无效"
		}
		val view = ensureView() ?: return "无法启动解析窗口：界面还没有就绪，请重试"

		// One probe at a time: a probe that is still live belongs to a page the
		// viewer has moved on from, and its Rust side is told so instead of
		// waiting out the whole 25 s budget.
		session?.let { previous -> fail(previous, "已开始解析别的剧集") }

		// The rule's headers belong to the play page, not only to the requests the
		// Rust side makes: several sites 403 a page that arrives without them.
		val forwardedHeaders = HashMap<String, String>()
		if (referer.isNotBlank()) forwardedHeaders["Referer"] = referer
		if (userAgent.isNotBlank()) forwardedHeaders["User-Agent"] = userAgent
		headers = forwardedHeaders

		val live = Session(token, scripts, channel)
		session = live
		Log.d(TAG, "probe $token: loading $url")

		view.stopLoading()
		if (forwardedHeaders.isEmpty()) view.loadUrl(url) else view.loadUrl(url, forwardedHeaders)
		return null
	}

	/** Blanks the page and forgets the token; the view stays warm and offscreen. */
	fun stop(token: String) {
		val live = session ?: return
		if (live.token != token) return
		session = null
		headers = emptyMap()
		view?.let {
			it.stopLoading()
			it.loadUrl("about:blank")
		}
		Log.d(TAG, "probe $token: stopped")
	}

	/**
	 * Loads one URL as a document of its own: the second attempt Rust spends on a
	 * play page whose player lives in a cross-origin iframe.
	 */
	fun loadFrame(token: String, url: String) {
		val live = session ?: return
		if (live.token != token) return
		val view = view ?: return
		if (!url.startsWith("http://", ignoreCase = true) &&
			!url.startsWith("https://", ignoreCase = true)
		) {
			return
		}
		// A fresh document: the interceptor splices the same scripts into it and
		// its own `window` resets the "already injected" guard by itself.
		Log.d(TAG, "probe $token: frame retry $url")
		view.stopLoading()
		if (headers.isEmpty()) view.loadUrl(url) else view.loadUrl(url, headers)
	}

	/** Activity teardown: the only path that destroys the view. */
	fun destroy() {
		// The host is going away mid-probe: fail it now rather than let the Rust
		// side spend the rest of the budget on a page that no longer exists.
		session?.let { fail(it, "解析窗口已关闭") }
		session = null
		headers = emptyMap()
		val current = view ?: return
		view = null
		(current.parent as? ViewGroup)?.removeView(current)
		current.stopLoading()
		// The object stays reachable from whatever document the WebView still
		// holds, so it goes before the WebView itself does.
		current.removeJavascriptInterface(BRIDGE_NAME)
		current.destroy()
	}

	/** The activity that can host a view right now, or null when there is none. */
	private fun liveActivity(): Activity? {
		val current = PluginManager.activity
		if (current != null && !current.isFinishing && !current.isDestroyed) return current
		if (!activity.isFinishing && !activity.isDestroyed) return activity
		return null
	}

	/**
	 * The persistent view, configured once.
	 *
	 * The settings mirror Kazumi's Android sniffer: a probe is a page bootstrap,
	 * not a browsing session — images blocked, no disk cache, no safe-browsing
	 * round trips — and media may start without a user gesture, which an
	 * invisible page can never provide.
	 *
	 * The view must be in the tree. Chromium throttles a WebView that never laid
	 * out, its player bootstrap then never runs, and the probe can only time out;
	 * so an attach failure is reported instead of waited for.
	 */
	private fun ensureView(): WebView? {
		view?.let { return it }
		// A plugin instance is created once, but the activity behind it is not:
		// a rotation or a screen wake-up destroys and recreates it. The manager
		// tracks the live one, so a view is never attached to a dead activity.
		val activity = liveActivity() ?: return null
		val created = WebView(activity)
		created.settings.javaScriptEnabled = true
		created.settings.domStorageEnabled = true
		created.settings.mediaPlaybackRequiresUserGesture = false
		created.settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
		created.settings.setSupportMultipleWindows(false)
		created.settings.blockNetworkImage = true
		created.settings.loadsImagesAutomatically = false
		created.settings.cacheMode = WebSettings.LOAD_NO_CACHE
		// Added in Android 8: before that the setting does not exist, it is not
		// merely ignored, so the call has to be guarded.
		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
			created.settings.safeBrowsingEnabled = false
		}
		created.addJavascriptInterface(Bridge(), BRIDGE_NAME)
		created.webViewClient = Client()

		val params = FrameLayout.LayoutParams(
			VIEW_WIDTH,
			VIEW_HEIGHT,
			Gravity.TOP or Gravity.START
		)
		params.leftMargin = -VIEW_WIDTH - 16
		// Low rather than zero: a fully transparent view may be skipped by the
		// compositor, while this one still lays out and still runs.
		created.alpha = 0.01f

		val parent = activity.findViewById<ViewGroup>(android.R.id.content)
			?: activity.window?.decorView as? ViewGroup
		if (parent == null) {
			created.destroy()
			return null
		}
		try {
			parent.addView(created, params)
		} catch (error: Throwable) {
			Log.d(TAG, "cannot attach the probe view: $error")
			created.destroy()
			return null
		}
		if (!created.isAttachedToWindow) {
			parent.removeView(created)
			created.destroy()
			return null
		}
		view = created
		return created
	}

	/**
	 * The interception fast path plus document-start injection.
	 *
	 * Called on a WebView worker thread: no UI calls, no WebView settings, no
	 * shared mutable state beyond the atomics in [Session].
	 */
	private inner class Client : WebViewClient() {
		override fun shouldInterceptRequest(
			view: WebView,
			request: WebResourceRequest
		): WebResourceResponse? {
			// After `stop` there is no probe to report to; the page the user is
			// finishing with may still be settling, so its requests are ignored.
			val live = session ?: return null
			val requested = try {
				request.url?.toString()
			} catch (error: Throwable) {
				null
			} ?: return null
			if (!requested.startsWith("http://", ignoreCase = true) &&
				!requested.startsWith("https://", ignoreCase = true)
			) {
				return null
			}

			// Every request, unfiltered: Rust owns the decision, it only needs to
			// know what the page asked for.
			forward(live, "request", requested, null)
			if (!isDocumentRequest(request)) return null
			// The frame's own document request is what tells Rust there is a frame
			// worth loading on its own later.
			if (!request.isForMainFrame) forward(live, "frame", requested, null)
			return documentResponse(live, request, requested)
		}

		override fun onPageStarted(view: WebView, pageUrl: String?, favicon: Bitmap?) {
			super.onPageStarted(view, pageUrl, favicon)
			// Second belt for a document the rewrite had to skip (a redirect, a
			// spent budget); the script's own guard keeps this from hooking twice.
			val live = session ?: return
			for (script in live.scripts) view.evaluateJavascript(script, null)
		}

		override fun onPageFinished(view: WebView, pageUrl: String?) {
			super.onPageFinished(view, pageUrl)
			val live = session ?: return
			for (script in live.scripts) view.evaluateJavascript(script, null)
		}

		override fun onReceivedError(
			view: WebView,
			request: WebResourceRequest,
			error: WebResourceError
		) {
			super.onReceivedError(view, request, error)
			// Sub-resource failures are routine on ad-heavy pages; only a page that
			// never loaded is worth failing the probe for.
			if (!request.isForMainFrame) return
			val live = session ?: return
			Log.d(TAG, "probe ${live.token}: main frame failed: ${error.description}")
			fail(live, "无法打开剧集页面")
		}
	}

	/** The page's way out: the injected scripts report through this object. */
	private inner class Bridge {
		/**
		 * `trusted` marks a playlist the script actually read: it saw `#EXTM3U` in
		 * the body, which is the only way a playlist with no extension in its URL
		 * can be named. The token says which probe the document belonged to.
		 */
		@JavascriptInterface
		fun report(token: String?, url: String?, trusted: Boolean) {
			val live = session ?: return
			val value = url?.trim() ?: return
			if (token != live.token) return
			if (value.isEmpty()) return
			if (value.startsWith("about:", ignoreCase = true)) return
			forward(live, if (trusted) "playlist" else "video", value, null)
		}

		@JavascriptInterface
		fun log(message: String?) {
			if (message == null) return
			if (logged.incrementAndGet() > MAX_LOG_LINES) return
			Log.d(TAG, "probe: " + message.take(MAX_LOG_CHARS))
		}
	}

	private fun forward(live: Session, source: String, url: String, contentType: String?) {
		if (live.forwarded.incrementAndGet() > MAX_FORWARDED) return
		val payload = JSObject()
		payload.put("event", "candidate")
		payload.put("token", live.token)
		payload.put("source", source)
		payload.put("url", url)
		if (contentType != null) payload.put("contentType", contentType)
		send(live, payload)
	}

	private fun fail(live: Session, message: String) {
		val payload = JSObject()
		payload.put("event", "failed")
		payload.put("token", live.token)
		payload.put("message", message)
		send(live, payload)
	}

	private fun send(live: Session, payload: JSObject) {
		try {
			live.channel.send(payload)
		} catch (error: Throwable) {
			Log.w(TAG, "cannot forward to the Rust probe: $error")
		}
	}

	/** Whether this request is for an HTML document, and therefore worth rewriting. */
	private fun isDocumentRequest(request: WebResourceRequest): Boolean {
		if (!request.method.equals("GET", ignoreCase = true)) return false
		val requestHeaders = try {
			request.requestHeaders
		} catch (error: Throwable) {
			null
		} ?: return false
		val destination = headerValue(requestHeaders, "Sec-Fetch-Dest")?.lowercase()
		if (!destination.isNullOrEmpty()) {
			return destination in DOCUMENT_DESTINATIONS
		}
		val accept = headerValue(requestHeaders, "Accept")
		if (accept != null && accept.contains("text/html", ignoreCase = true)) return true
		// Without that hint the extension (or its absence) is all there is. A JSON
		// or image body guessed this way is rejected by the content type check in
		// [splicedResponse] and loaded by the WebView untouched.
		return isNavigationPath(request.url?.path)
	}

	private fun isNavigationPath(path: String?): Boolean {
		val value = path?.lowercase() ?: return false
		if (value.isEmpty()) return false
		val last = value.substringAfterLast('/')
		if (last.isEmpty()) return true
		val dot = last.lastIndexOf('.')
		if (dot < 0) return true
		return last.substring(dot + 1) in DOCUMENT_EXTENSIONS
	}

	/**
	 * Fetches a document and serves it back with the injected scripts spliced in.
	 *
	 * Every failure path returns null, which means "let the WebView do what it
	 * would have done": the rewrite may make a probe better, never worse.
	 */
	private fun documentResponse(
		live: Session,
		request: WebResourceRequest,
		requested: String
	): WebResourceResponse? {
		if (live.rewrites.incrementAndGet() > MAX_DOCUMENTS) return null
		if (live.scripts.isEmpty()) return null

		var connection: HttpURLConnection? = null
		try {
			var target = requested
			var hops = 0
			while (true) {
				connection = openDocument(request, target)
				val code = connection.responseCode
				val location = connection.getHeaderField("Location")
				if (code in 300..399 && !location.isNullOrBlank()) {
					if (hops++ >= MAX_REDIRECTS) return null
					val next = URL(URL(target), location).toString()
					if (!next.startsWith("http://", ignoreCase = true) &&
						!next.startsWith("https://", ignoreCase = true)
					) {
						return null
					}
					connection.disconnect()
					connection = null
					target = next
					continue
				}
				if (code != HttpURLConnection.HTTP_OK) {
					Log.d(TAG, "probe ${live.token}: $requested answered $code, not rewriting it")
					return null
				}
				break
			}

			val open = connection ?: return null
			// A redirected body served under the requested URL would resolve the
			// page's relative URLs against the wrong base. Hand it back instead: the
			// WebView follows the redirect itself and asks again for the real URL.
			if (target != requested) {
				Log.d(TAG, "probe ${live.token}: $requested redirects, letting the WebView follow")
				return null
			}
			return splicedResponse(live, open, requested)
		} catch (error: Throwable) {
			Log.d(TAG, "probe ${live.token}: cannot rewrite $requested ($error)")
			return null
		} finally {
			try {
				connection?.disconnect()
			} catch (error: Throwable) {
				// Already released by a redirect hop.
			}
		}
	}

	/** The spliced document as a response, or null when it is not a plain page. */
	private fun splicedResponse(
		live: Session,
		connection: HttpURLConnection,
		requested: String
	): WebResourceResponse? {
		val contentType = connection.contentType
		val mime = contentType?.substringBefore(';')?.trim()?.lowercase()
		if (mime != null && mime != "text/html" && mime != "application/xhtml+xml") {
			Log.d(TAG, "probe ${live.token}: $requested is $mime, not a page")
			// A navigation whose answer is not a page may be the playlist itself.
			// The type is the only thing that can say so, and whether it does is
			// Rust's decision, not ours.
			forward(live, "request", requested, mime)
			return null
		}
		if (connection.contentLengthLong > MAX_DOCUMENT_BYTES) {
			Log.d(TAG, "probe ${live.token}: $requested is too large to rewrite")
			return null
		}

		val raw = readCapped(connection.inputStream, MAX_DOCUMENT_BYTES.toInt()) ?: return null
		val charset = charsetOf(contentType)
		val document = splice(str = String(raw, charset), scripts = live.scripts) ?: return null
		val bytes = try {
			document.toByteArray(charset)
		} catch (error: Throwable) {
			// A character the declared charset cannot carry: serve the page as it
			// arrived rather than a corrupted one.
			return null
		}

		// A synthetic response does not fill WebView's cookie jar, so a page that
		// signs its player bootstrap in with a Set-Cookie would break under the
		// rewrite; they are copied by hand instead.
		copyCookies(connection, requested)

		Log.d(TAG, "probe ${live.token}: rewriting $requested (${bytes.size} bytes, ${charset.name()})")
		return WebResourceResponse(
			mime ?: "text/html",
			charset.name(),
			HttpURLConnection.HTTP_OK,
			connection.responseMessage ?: "OK",
			HashMap(),
			ByteArrayInputStream(bytes)
		)
	}

	/**
	 * A connection shaped like the request the WebView would have made.
	 *
	 * `Accept-Encoding` is pinned to `identity` because nothing here decodes
	 * gzip, and a body served with an encoding we ignored would reach the page as
	 * binary garbage. Cookies come from the shared jar.
	 */
	private fun openDocument(request: WebResourceRequest, url: String): HttpURLConnection {
		val connection = URL(url).openConnection() as HttpURLConnection
		connection.instanceFollowRedirects = false
		connection.connectTimeout = FETCH_TIMEOUT_MS
		connection.readTimeout = FETCH_TIMEOUT_MS
		connection.requestMethod = "GET"
		connection.useCaches = false

		val requestHeaders = try {
			request.requestHeaders ?: emptyMap()
		} catch (error: Throwable) {
			emptyMap()
		}
		for ((name, value) in requestHeaders) {
			if (name.lowercase() in UNFORWARDED_HEADERS) continue
			try {
				connection.setRequestProperty(name, value)
			} catch (error: Throwable) {
				// `Host`, `Content-Length` and friends belong to the connection
				// itself; skipping one keeps the rest of the request intact.
			}
		}
		connection.setRequestProperty("Accept-Encoding", "identity")

		val cookie = headerValue(requestHeaders, "Cookie") ?: cookieFor(url)
		if (!cookie.isNullOrBlank()) {
			try {
				connection.setRequestProperty("Cookie", cookie)
			} catch (error: Throwable) {
				// Not fatal: the page then loads logged out, which is how it would
				// have loaded without this rewrite anyway.
			}
		}
		return connection
	}

	private fun cookieFor(url: String): String? =
		try {
			CookieManager.getInstance().getCookie(url)
		} catch (error: Throwable) {
			Log.d(TAG, "cannot read cookies for $url: $error")
			null
		}

	/** Copies a rewritten response's `Set-Cookie` into the shared jar. */
	private fun copyCookies(connection: HttpURLConnection, url: String) {
		try {
			val manager = CookieManager.getInstance()
			for ((name, values) in connection.headerFields) {
				if (name == null || !name.equals("Set-Cookie", ignoreCase = true)) continue
				for (cookie in values ?: emptyList()) {
					try {
						manager.setCookie(url, cookie)
					} catch (error: Throwable) {
						// A malformed cookie is the server's problem, not the probe's.
					}
				}
			}
		} catch (error: Throwable) {
			Log.d(TAG, "cannot copy cookies for $url: $error")
		}
	}

	/**
	 * Reads a body up to `limit` bytes, or null when it is larger.
	 *
	 * The stream is always closed here, so neither a rewritten page nor a rejected
	 * one leaves the connection's stream open on a worker thread.
	 */
	private fun readCapped(stream: InputStream, limit: Int): ByteArray? {
		try {
			val buffer = ByteArrayOutputStream(minOf(limit, 64 * 1024))
			val chunk = ByteArray(16 * 1024)
			while (true) {
				val read = stream.read(chunk)
				if (read < 0) return buffer.toByteArray()
				if (buffer.size() + read > limit) return null
				buffer.write(chunk, 0, read)
			}
		} finally {
			try {
				stream.close()
			} catch (error: Throwable) {
				// The connection closes it too; nothing to do.
			}
		}
	}

	private fun charsetOf(contentType: String?): Charset {
		val name = contentType
			?.let { CHARSET_PARAM.find(it)?.groupValues?.getOrNull(1) }
			?.trim()
			?.trim('"', '\'')
		if (!name.isNullOrEmpty()) {
			try {
				return Charset.forName(name)
			} catch (error: Throwable) {
				Log.d(TAG, "unknown charset $name, using UTF-8")
			}
		}
		return Charsets.UTF_8
	}

	/**
	 * The document with the injected scripts as its first scripts.
	 *
	 * Anchoring on `<head>` matters: a page that streams its HTML would otherwise
	 * get a script inside a tag. Each script is its own element so a page rule
	 * that cancels one cannot take the others with it.
	 */
	private fun splice(str: String, scripts: List<String>): String? {
		if (str.isBlank()) return null
		val tags = scripts.joinToString(separator = "") { "<script>" + it + "</script>" }
		// A byte order mark stays in front of the document, never behind a script.
		val start = if (str.startsWith("\uFEFF")) 1 else 0
		val head = openingTagEnd(str, "<head", start)
		if (head > 0) return str.substring(0, head) + tags + str.substring(head)
		val body = openingTagEnd(str, "<body", start)
		if (body > 0) return str.substring(0, body) + tags + str.substring(body)
		// A fragment or a document without a doctype: the scripts still go first.
		return str.substring(0, start) + tags + str.substring(start)
	}

	/** The index just past the `>` that closes `needle`, -1 when there is none. */
	private fun openingTagEnd(str: String, needle: String, from: Int): Int {
		var index = str.indexOf(needle, from, ignoreCase = true)
		while (index >= 0) {
			val after = index + needle.length
			val next = str.getOrNull(after)
			// `<header>` also starts with `<head`; only a real tag boundary counts.
			if (next == null || next == '>' || next.isWhitespace()) {
				val close = str.indexOf('>', after)
				return if (close < 0) -1 else close + 1
			}
			index = str.indexOf(needle, after, ignoreCase = true)
		}
		return -1
	}

	private fun headerValue(headers: Map<String, String>, name: String): String? {
		for ((key, value) in headers) {
			if (key.equals(name, ignoreCase = true)) return value
		}
		return null
	}

	private companion object {
		/** Logcat tag shared with the rest of the host. */
		const val TAG = "NeoTV"

		/** The JavaScript object the injected scripts report through. */
		const val BRIDGE_NAME = "NeoTVProbe"

		const val VIEW_WIDTH = 480
		const val VIEW_HEIGHT = 270

		/** Rewritten documents per probe: enough for a page and its frame. */
		const val MAX_DOCUMENTS = 8
		const val MAX_DOCUMENT_BYTES = 2_000_000L
		const val MAX_REDIRECTS = 5
		const val FETCH_TIMEOUT_MS = 5_000

		/**
		 * Candidates forwarded per probe. A page makes tens of requests, not
		 * thousands; the cap only stops a pathological page from turning the
		 * bridge into the bottleneck.
		 */
		const val MAX_FORWARDED = 400

		/** Script log lines the host will write, and how much of each. */
		const val MAX_LOG_LINES = 400
		const val MAX_LOG_CHARS = 300

		val DOCUMENT_DESTINATIONS = setOf("document", "iframe", "frame")
		val DOCUMENT_EXTENSIONS = setOf("html", "htm", "xhtml", "shtml", "php")

		/**
		 * Headers the rewrite must not copy from the WebView's request: they
		 * belong to the connection (`Host`, `Connection`), would ask for an
		 * encoding we serve decoded (`Accept-Encoding`), or are meaningless for a
		 * bare GET.
		 */
		val UNFORWARDED_HEADERS = setOf(
			"host",
			"connection",
			"content-length",
			"content-type",
			"accept-encoding",
			"transfer-encoding",
			"te",
			"upgrade",
			"keep-alive",
			"expect",
			"proxy-connection",
			"proxy-authorization"
		)

		val CHARSET_PARAM = Regex("""charset\s*=\s*([^;]+)""", RegexOption.IGNORE_CASE)
	}
}
