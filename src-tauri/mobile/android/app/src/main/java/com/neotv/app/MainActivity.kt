package com.neotv.app

import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.RoundedCorner
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.MimeTypeMap
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.enableEdgeToEdge
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.android.material.color.utilities.DynamicColor
import com.google.android.material.color.utilities.DynamicScheme
import com.google.android.material.color.utilities.Hct
import com.google.android.material.color.utilities.MaterialDynamicColors
import com.google.android.material.color.utilities.TonalPalette
import com.google.android.material.color.utilities.Variant
import java.io.File
import org.json.JSONObject

/**
 * Edge-to-edge host activity.
 *
 * Android owns the areas the web layer cannot see by itself: the status bar and
 * display cutout along the top edge, the navigation bar along the bottom edge,
 * and the system gesture zones — the home swipe strip on the bottom edge and
 * the back swipe strips down the left and right edges, where the system takes
 * the gesture before the page can.
 *
 * `env(safe-area-inset-*)` is not populated in an Android WebView, so the real
 * values are read from WindowInsets here and published to the page as CSS
 * custom properties (`--inset-*`, `--gesture-*`; derived tokens live in
 * layout.css). Bars stay visible for the normal UI; the player asks for
 * immersive mode over the JS bridge and gets it back on the way out.
 *
 * The same bridge publishes the Material You colour scheme the system built
 * from the wallpaper, so the page can paint its own surfaces in the phone's
 * palette instead of keeping a hard-coded one.
 */
class MainActivity : TauriActivity() {
	private var webView: WebView? = null
	private var immersive = false
	private var dark = true
	private var published: String? = null

	/* Material You scheme, memoised against the seed it was derived from. */
	@Volatile
	private var paletteSeed = 0

	@Volatile
	private var paletteJson: String? = null

	@Volatile
	private var insetsJson = ZERO_INSETS

	override fun onCreate(savedInstanceState: Bundle?) {
		enableEdgeToEdge()
		super.onCreate(savedInstanceState)
		dark = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
			Configuration.UI_MODE_NIGHT_YES
		applySystemBars()
	}

	override fun onResume() {
		super.onResume()
		applySystemBars()
		publishInsets()
	}

	override fun onDestroy() {
		releaseProbe()
		super.onDestroy()
	}

	override fun onWebViewCreate(webView: WebView) {
		super.onWebViewCreate(webView)
		this.webView = webView
		// The page re-reads this on every navigation, so a reload never loses
		// the values; the listener below pushes later changes (rotation,
		// bars hidden by the player, cutout changes).
		webView.addJavascriptInterface(Bridge(), "NeoTVAndroid")
		ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, windowInsets ->
			publishInsets(windowInsets)
			windowInsets
		}
		window.decorView.requestApplyInsets()
	}

	/**
	 * Radius of the rounded display corners in pixels, 0 when the panel is
	 * square. A round corner is not an inset: nothing is reported for it, but
	 * it still shaves the area near each corner, so edge-hugging chrome has to
	 * step in by half of it. API 31 (Android 12) is the first release that
	 * reports it.
	 */
	private fun maxCornerRadius(): Float {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return 0f
		val insets = window.decorView.rootWindowInsets ?: return 0f
		val positions = intArrayOf(
			RoundedCorner.POSITION_TOP_LEFT,
			RoundedCorner.POSITION_TOP_RIGHT,
			RoundedCorner.POSITION_BOTTOM_RIGHT,
			RoundedCorner.POSITION_BOTTOM_LEFT
		)
		var largest = 0f
		for (position in positions) {
			val corner = insets.getRoundedCorner(position) ?: continue
			if (corner.radius > largest) largest = corner.radius.toFloat()
		}
		return largest
	}

	/** Bars follow the page's theme override, not only the system setting. */
	private fun applySystemBars() {
		val controller = WindowCompat.getInsetsController(window, window.decorView)
		controller.isAppearanceLightStatusBars = !dark
		controller.isAppearanceLightNavigationBars = !dark
		if (immersive) {
			controller.systemBarsBehavior =
				WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
			controller.hide(WindowInsetsCompat.Type.systemBars())
		} else {
			controller.show(WindowInsetsCompat.Type.systemBars())
		}
		window.decorView.requestApplyInsets()
	}

	/* -----------------------------------------------------------------------
	 * Material You
	 * -------------------------------------------------------------------- */

	/**
	 * The dynamic colour scheme Android generated from the wallpaper, as
	 * `{ seed, light: {...}, dark: {...} }` where every value is `#rrggbb`, or
	 * null when the device has no dynamic palette (pre-12, OEM without it, a
	 * failed resource read).
	 *
	 * Android 12+ publishes its palettes as framework colour resources
	 * (`system_accent1_500` … `system_neutral2_500`) rather than as settings, so
	 * each one carries the hue and chroma the platform picked off the wallpaper.
	 * Feeding those back into the tonal-palette maths Material itself uses — the
	 * library is already a dependency — reproduces the exact role set Android
	 * applied to its own surfaces, in both modes, including the tones the
	 * framework only stores as a tonal ramp (40, 80, 90, 98 …).
	 *
	 * Every read is best effort: a missing resource, a pre-12 device or a broken
	 * palette yields null and the page keeps its own amber palette.
	 */
	private fun materialYouJson(seed: Int): String? {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return null

		fun palette(id: Int): TonalPalette? {
			val argb = systemColor(id) ?: return null
			val hct = Hct.fromInt(argb)
			return TonalPalette.fromHueAndChroma(hct.hue, hct.chroma)
		}

		return try {
			val source = Hct.fromInt(seed)
			val primary = palette(android.R.color.system_accent1_500) ?: return null
			val fallback = TonalPalette.fromHueAndChroma(source.hue, source.chroma)
			val secondary = palette(android.R.color.system_accent2_500) ?: fallback
			val tertiary = palette(android.R.color.system_accent3_500) ?: fallback
			val neutral = palette(android.R.color.system_neutral1_500)
				?: TonalPalette.fromHueAndChroma(source.hue, 4.0)
			val neutralVariant = palette(android.R.color.system_neutral2_500)
				?: TonalPalette.fromHueAndChroma(source.hue, 8.0)

			fun scheme(dark: Boolean) = DynamicScheme(
				source,
				Variant.TONAL_SPOT,
				dark,
				0.0,
				primary,
				secondary,
				tertiary,
				neutral,
				neutralVariant
			)

			JSONObject()
				.put("seed", hexOf(seed))
				.put("light", rolesOf(scheme(false)))
				.put("dark", rolesOf(scheme(true)))
				.toString()
		} catch (error: Throwable) {
			// A hostile palette must never take the bridge down with it.
			null
		}
	}

	/** One mode's role colours, keyed by their Material names. */
	private fun rolesOf(scheme: DynamicScheme): JSONObject {
		val colors = MaterialDynamicColors()
		val roles = JSONObject()

		fun role(name: String, color: DynamicColor) {
			roles.put(name, hexOf(color.getArgb(scheme)))
		}

		role("primary", colors.primary())
		role("onPrimary", colors.onPrimary())
		role("primaryContainer", colors.primaryContainer())
		role("onPrimaryContainer", colors.onPrimaryContainer())
		role("secondary", colors.secondary())
		role("secondaryContainer", colors.secondaryContainer())
		role("onSecondaryContainer", colors.onSecondaryContainer())
		role("tertiary", colors.tertiary())
		role("tertiaryContainer", colors.tertiaryContainer())
		role("error", colors.error())
		role("onError", colors.onError())
		role("surface", colors.surface())
		role("surfaceContainerLowest", colors.surfaceContainerLowest())
		role("surfaceContainerLow", colors.surfaceContainerLow())
		role("surfaceContainer", colors.surfaceContainer())
		role("surfaceContainerHigh", colors.surfaceContainerHigh())
		role("surfaceContainerHighest", colors.surfaceContainerHighest())
		role("onSurface", colors.onSurface())
		role("onSurfaceVariant", colors.onSurfaceVariant())
		role("surfaceVariant", colors.surfaceVariant())
		role("outline", colors.outline())
		role("outlineVariant", colors.outlineVariant())
		role("inverseSurface", colors.inverseSurface())
		role("inverseOnSurface", colors.inverseOnSurface())
		role("scrim", colors.scrim())

		return roles
	}

	/** A framework colour resource, or null when the platform has no such id. */
	private fun systemColor(id: Int): Int? =
		try {
			resources.getColor(id, null)
		} catch (error: Throwable) {
			null
		}

	private fun hexOf(argb: Int): String {
		val rgb = argb and 0xFFFFFF
		return "#" + rgb.toString(16).padStart(6, '0')
	}

	private fun publishInsets(windowInsets: WindowInsetsCompat? = null) {
		val insets = windowInsets ?: ViewCompat.getRootWindowInsets(window.decorView) ?: return
		val density = resources.displayMetrics.density.takeIf { it > 0f } ?: 1f

		/* Hidden bars report 0, the cutout keeps reporting: exactly what the
		   player wants, since it covers the screen with video. */
		val bars = insets.getInsets(
			WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
		)
		val gestures = insets.getInsets(WindowInsetsCompat.Type.systemGestures())

		val json = JSONObject()
			.put("top", bars.top / density)
			.put("right", bars.right / density)
			.put("bottom", bars.bottom / density)
			.put("left", bars.left / density)
			.put("gestureBottom", gestures.bottom / density)
			.put("gestureSide", maxOf(gestures.left, gestures.right) / density)
			.put("cornerRadius", maxCornerRadius() / density)
			.toString()

		insetsJson = json
		if (json == published) return
		published = json

		val script = """
			(function (i) {
				var s = document.documentElement.style;
				s.setProperty('--inset-top', i.top + 'px');
				s.setProperty('--inset-right', i.right + 'px');
				s.setProperty('--inset-bottom', i.bottom + 'px');
				s.setProperty('--inset-left', i.left + 'px');
				s.setProperty('--gesture-bottom', i.gestureBottom + 'px');
				s.setProperty('--gesture-side', i.gestureSide + 'px');
				s.setProperty('--corner-radius', i.cornerRadius + 'px');
				window.dispatchEvent(new CustomEvent('neotv:insets', { detail: i }));
			})($json);
		""".trimIndent()

		webView?.evaluateJavascript(script, null)
	}

	/* -----------------------------------------------------------------------
	 * Episode probing
	 * -------------------------------------------------------------------- */

	/*
	 * The probe runs in a WebView of its own: Tauri owns the app's single one
	 * along with its WebViewClient and IPC, and the probe has to watch every
	 * request a play page makes without changing how the app itself talks to
	 * the host.
	 */
	private var probeView: WebView? = null
	private var probeId: String? = null
	private var probeTimer: Runnable? = null

	/**
	 * Loads a play page in an invisible WebView and reports the first playlist
	 * or video URL it asks for.
	 *
	 * A Kazumi rule's play page normally mounts a cloud parser and only then
	 * requests the `m3u8`, so nothing short of running the page can name the
	 * stream. Desktop opens a hidden window for this; a phone has a single
	 * WebView, so the probe brings its own — 480×270, parked left of the screen,
	 * and destroyed as soon as it reports, fails, or spends its 25 s budget.
	 *
	 * The answer travels through `window.__neotvProbeResult(id, url, error)`
	 * because a `@JavascriptInterface` call cannot return a promise. One probe
	 * at a time: a second call means the page moved on to another episode.
	 */
	private fun startProbe(id: String, url: String, userAgent: String, referer: String) {
		if (!url.startsWith("http://") && !url.startsWith("https://")) {
			reportProbe(id, null, "剧集地址无效")
			return
		}

		val view = WebView(this)
		view.settings.javaScriptEnabled = true
		view.settings.domStorageEnabled = true
		view.settings.mediaPlaybackRequiresUserGesture = false
		view.settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
		view.settings.setSupportMultipleWindows(false)
		// A probe is a page bootstrap, not a browsing session: no images, no disk
		// cache, no safe-browsing round trips. These mirror the settings Kazumi's
		// Android sniffer runs with, and keep an off-screen page cheap on a phone.
		view.settings.blockNetworkImage = true
		view.settings.loadsImagesAutomatically = false
		view.settings.cacheMode = WebSettings.LOAD_NO_CACHE
		// Added in Android 8: before that the setting does not exist, it is not
		// merely ignored, so the call has to be guarded.
		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
			view.settings.safeBrowsingEnabled = false
		}
		// The rule's UA decides whether the page believes it can play at all;
		// an empty one keeps the WebView's own.
		if (userAgent.isNotBlank()) view.settings.userAgentString = userAgent

		// The sniffer half of the probe: a page that assembles its playlist in
		// JavaScript never shows up as a request, so the injected script reports
		// it through this object instead.
		view.addJavascriptInterface(ProbeReport(id), PROBE_INTERFACE)

		view.webViewClient = object : WebViewClient() {
			/* Called on a WebView worker thread: the URL is handed to the UI
			   thread, which owns the probe state. Returning null lets the
			   request through untouched. */
			override fun shouldInterceptRequest(
				view: WebView,
				request: WebResourceRequest
			): WebResourceResponse? {
				val requested = request.url?.toString()
				if (requested != null && isMediaUrl(requested)) {
					window.decorView.post { finishProbe(id, requested, null) }
				}
				return null
			}

			override fun onPageStarted(view: WebView, pageUrl: String?, favicon: Bitmap?) {
				super.onPageStarted(view, pageUrl, favicon)
				// Best effort at the earliest moment a document exists: the hooks have
				// to be in place before the page's own player bootstrap runs.
				if (probeId == id) view.evaluateJavascript(PROBE_SNIFFER, null)
			}

			override fun onPageFinished(view: WebView, pageUrl: String?) {
				super.onPageFinished(view, pageUrl)
				// The timeout may already have closed this probe.
				if (probeId != id) return
				// Again after load: a document can be replaced without a fresh
				// onPageStarted, and the script refuses to install itself twice.
				view.evaluateJavascript(PROBE_SNIFFER, null)
				view.evaluateJavascript(PROBE_NUDGE, null)
			}

			override fun onReceivedError(
				view: WebView,
				request: WebResourceRequest,
				error: WebResourceError
			) {
				super.onReceivedError(view, request, error)
				// Sub-resource failures are routine on ad-heavy pages; only a page
				// that never loaded is worth failing the probe for.
				if (request.isForMainFrame) {
					window.decorView.post { finishProbe(id, null, "无法打开剧集页面") }
				}
			}
		}

		probeView = view
		probeId = id
		val timer = Runnable { finishProbe(id, null, PROBE_TIMEOUT_MESSAGE) }
		probeTimer = timer
		window.decorView.postDelayed(timer, PROBE_TIMEOUT_MS)

		// Off-screen rather than gone: a view that never lays out is throttled by
		// Chromium and its player bootstrap does not run. The alpha keeps it out
		// of sight should a future layout change move it back on screen.
		val params = FrameLayout.LayoutParams(
			PROBE_WIDTH,
			PROBE_HEIGHT,
			Gravity.TOP or Gravity.START
		)
		params.leftMargin = -PROBE_WIDTH - 16
		view.alpha = 0.01f
		(window.decorView as? ViewGroup)?.addView(view, params)

		// The rule's headers belong to the play page, not only to the requests
		// the Rust side makes: several sites 403 a page that arrives without them.
		val headers = HashMap<String, String>()
		if (referer.isNotBlank()) headers["Referer"] = referer
		if (userAgent.isNotBlank()) headers["User-Agent"] = userAgent
		if (headers.isEmpty()) view.loadUrl(url) else view.loadUrl(url, headers)
	}

	/**
	 * Ends the live probe and tells the page how it went; `url` and `error` are
	 * mutually exclusive.
	 *
	 * Runs on the UI thread and ignores a report that no longer belongs to the
	 * live probe, so a request landing after the timeout cannot resolve a call
	 * that has already failed.
	 */
	private fun finishProbe(id: String, url: String?, error: String?) {
		if (probeId != id) return
		probeId = null
		probeTimer?.let { window.decorView.removeCallbacks(it) }
		probeTimer = null
		dropProbeView()
		reportProbe(id, url, error)
	}

	/** The activity is going away: the page can no longer hear an answer. */
	private fun releaseProbe() {
		probeId = null
		probeTimer?.let { window.decorView.removeCallbacks(it) }
		probeTimer = null
		dropProbeView()
	}

	private fun dropProbeView() {
		val view = probeView ?: return
		probeView = null
		(view.parent as? ViewGroup)?.removeView(view)
		view.stopLoading()
		// The object stays reachable from whatever document the WebView still
		// holds, so it goes before the WebView itself does.
		view.removeJavascriptInterface(PROBE_INTERFACE)
		view.destroy()
	}

	/** A URL the player can open, minus the ad hosts play pages like to append. */
	private fun isMediaUrl(url: String): Boolean {
		if (!MEDIA_URL.containsMatchIn(url)) return false
		// The same blocklist as Kazumi's Android sniffer: on plenty of pages the
		// first `.mp4` request belongs to an ad, not to the episode.
		return BLOCKED_HOSTS.none { url.contains(it, ignoreCase = true) }
	}

	/**
	 * The sniffer's way out of the page.
	 *
	 * `shouldInterceptRequest` sees every request, but a player that builds its
	 * playlist URL in JavaScript — or wraps the stream in a blob for MSE — never
	 * makes a request that can be intercepted. The injected script calls this
	 * instead. The JavaScript bridge thread is not the UI thread, so the URL is
	 * posted like every other probe report.
	 */
	inner class ProbeReport(private val id: String) {
		@JavascriptInterface
		fun report(url: String) {
			if (!isMediaUrl(url)) return
			window.decorView.post { finishProbe(id, url, null) }
		}
	}

	/** Hands the outcome to the page; `JSONObject.quote` keeps URLs and messages safe. */
	private fun reportProbe(id: String, url: String?, error: String?) {
		val script = "window.__neotvProbeResult && window.__neotvProbeResult(" +
			JSONObject.quote(id) + ", " +
			(url?.let { JSONObject.quote(it) } ?: "null") + ", " +
			(error?.let { JSONObject.quote(it) } ?: "null") + ")"
		webView?.evaluateJavascript(script, null)
	}

	/* -----------------------------------------------------------------------
	 * Downloads
	 * -------------------------------------------------------------------- */

	/**
	 * `content://` uri for an app-private path, or null when the FileProvider
	 * cannot expose it.
	 *
	 * Android 7+ refuses a `file://` uri in an outgoing intent
	 * (`FileUriExposedException`), so another app can only read these files
	 * through the provider declared in the manifest. The roots it may serve live
	 * in `res/xml/file_paths.xml`; a path outside them fails here instead of
	 * throwing at the caller.
	 */
	private fun contentUriOf(path: String): Uri? {
		if (path.isBlank()) return null
		return try {
			// The manifest registers the provider as ${applicationId}.fileprovider,
			// and this app's applicationId is its package name.
			FileProvider.getUriForFile(this, "$packageName.fileprovider", File(path))
		} catch (error: Throwable) {
			Log.w(TAG, "cannot expose $path to the system: $error")
			null
		}
	}

	/** Videos are the product; anything else still leaves as a generic video type. */
	private fun mimeOf(path: String): String {
		val extension = File(path).extension.lowercase()
		val guessed = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
		return if (guessed != null && (guessed.startsWith("video/") || guessed.startsWith("audio/"))) {
			guessed
		} else {
			"video/*"
		}
	}

	private fun openFilePath(path: String): Boolean {
		val uri = contentUriOf(path) ?: return false
		val intent = Intent(Intent.ACTION_VIEW)
			.setDataAndType(uri, mimeOf(path))
			.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
		return launch(intent)
	}

	private fun openFolderPath(path: String): Boolean {
		val uri = contentUriOf(path) ?: return false
		/* A folder has no MIME type of its own: the document contract is
		   `resource/folder`, and the managers that do not implement it only take
		   the generic list type. Both are tried before giving up. */
		for (type in FOLDER_TYPES) {
			val intent = Intent(Intent.ACTION_VIEW)
				.setDataAndType(uri, type)
				.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
			if (launch(intent)) return true
		}
		return false
	}

	/**
	 * Starts an intent and reports whether anything took it.
	 *
	 * The bridge call is synchronous — the page asks "did this open?" and draws
	 * its state from the answer — so the launch stays on the calling thread.
	 * `startActivity` is a binder call and legal there, and the failures worth
	 * reporting (`ActivityNotFoundException`, `SecurityException`) are thrown
	 * synchronously, which is exactly why this returns a Boolean.
	 */
	private fun launch(intent: Intent): Boolean {
		return try {
			startActivity(intent)
			true
		} catch (error: ActivityNotFoundException) {
			Log.w(TAG, "no activity handles ${intent.type}")
			false
		} catch (error: SecurityException) {
			Log.w(TAG, "not allowed to open ${intent.type}: $error")
			false
		}
	}

	/** WebView bridges are called off the UI thread, so everything posts back. */
	inner class Bridge {
		@JavascriptInterface
		fun insets(): String = insetsJson

		/**
		 * Material You roles as JSON, `""` when the device has no dynamic palette.
		 *
		 * The page asks again whenever it comes back to the foreground, so the
		 * result is cached against the seed colour: a wallpaper change shows up
		 * on the next resume, and every other resume costs one resource read.
		 */
		@JavascriptInterface
		fun palette(): String {
			if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return ""
			val seed = systemColor(android.R.color.system_accent1_500) ?: return ""
			if (seed == paletteSeed) paletteJson?.let { return it }
			val json = materialYouJson(seed) ?: return ""
			paletteSeed = seed
			paletteJson = json
			return json
		}

		/**
		 * Orientation lock for the player. `landscape` follows the sensor so the
		 * video plays in either handedness, `portrait` is the same the other way
		 * round, and `auto` hands the screen back to the system (and to the user's
		 * rotation lock). Anything unknown is treated as `auto`.
		 */
		@JavascriptInterface
		fun setOrientation(mode: String) {
			window.decorView.post {
				requestedOrientation = when (mode) {
					"landscape" -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
					"portrait" -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
					else -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
				}
			}
		}

		@JavascriptInterface
		fun setImmersive(value: Boolean) {
			window.decorView.post {
				immersive = value
				applySystemBars()
				publishInsets()
			}
		}

		@JavascriptInterface
		fun setDark(value: Boolean) {
			window.decorView.post {
				dark = value
				applySystemBars()
			}
		}

		/**
		 * Starts a media probe for `id`; the answer arrives later through
		 * `window.__neotvProbeResult`. `userAgent` and `referer` are the rule's
		 * headers, empty when the rule has none of its own.
		 */
		@JavascriptInterface
		fun probeMedia(id: String, url: String, userAgent: String, referer: String) {
			runOnUiThread {
				// A queued call can land after the activity is gone; a WebView built
				// on a destroyed activity would leak and crash.
				if (!isFinishing && !isDestroyed) {
					probeId?.let { previous -> finishProbe(previous, null, "已开始解析别的剧集") }
					startProbe(id, url, userAgent, referer)
				}
			}
		}

		/**
		 * Opens a downloaded file with whatever the device installed for it. False
		 * means nothing could take it (no player, a path outside the FileProvider's
		 * roots); the page says so instead of going quiet.
		 */
		@JavascriptInterface
		fun openFile(path: String): Boolean = openFilePath(path)

		/**
		 * Opens the download folder. An app-private folder has no file manager on
		 * most phones, so false is the normal answer there; the downloads screen
		 * explains where the files are instead of offering a dead button.
		 */
		@JavascriptInterface
		fun openFolder(path: String): Boolean = openFolderPath(path)
	}

	private companion object {
		const val ZERO_INSETS =
			"""{"top":0,"right":0,"bottom":0,"left":0,"gestureBottom":0,"gestureSide":0,"cornerRadius":0}"""

		/** Logcat tag for the failures the page also hears about. */
		const val TAG = "NeoTV"

		/* Same budget as the desktop probe (probe.rs), so both platforms wait the
		   same time before the same "try another road" advice. */
		const val PROBE_TIMEOUT_MS = 25_000L
		const val PROBE_WIDTH = 480
		const val PROBE_HEIGHT = 270
		const val PROBE_TIMEOUT_MESSAGE = "解析超时：25 秒内没有看到视频流，可以重试或换个线路"

		/** The URL shapes the Rust sniffer accepts, and the only ones it can play. */
		val MEDIA_URL = Regex("""\.(m3u8|mp4)(\?|$)""", RegexOption.IGNORE_CASE)

		/** What `ACTION_VIEW` needs to show a folder, in preference order. */
		val FOLDER_TYPES = arrayOf("resource/folder", "text/uri-list")

		/**
		 * Injected once the page has loaded: several players only start their
		 * bootstrap from a tap or a `play()`. Both are harmless in a probe nobody
		 * is watching, and the timers catch pages whose player mounts late.
		 */
		val PROBE_NUDGE = """
			(function () {
			  function nudge() {
			    try {
			      var media = document.querySelectorAll('video');
			      for (var i = 0; i < media.length; i++) {
			        try {
			          media[i].muted = true;
			          var played = media[i].play();
			          if (played && played.catch) played.catch(function () {});
			        } catch (err) {}
			      }
			      var buttons = document.querySelectorAll('.vjs-big-play-button, .artplayer-play-btn, .dplayer-play-icon, .xgplayer-start, [class*="play-btn"], [class*="playBtn"]');
			      for (var j = 0; j < buttons.length; j++) {
			        try { buttons[j].click(); } catch (err) {}
			      }
			    } catch (err) {}
			  }
			  nudge();
			  setTimeout(nudge, 2500);
			  setTimeout(nudge, 6000);
			})();
		""".trimIndent()

		/** The JavaScript object the injected sniffer reports through. */
		const val PROBE_INTERFACE = "NeoTVProbe"

		/** Ad hosts that must never resolve a probe (the list Kazumi's sniffer uses). */
		val BLOCKED_HOSTS = arrayOf(
			"googleads",
			"googlesyndication.com",
			"adtrafficquality",
			"prestrain.html"
		)

		/**
		 * The same sniffer shape as probe.rs, except that it reports through
		 * `PROBE_INTERFACE` instead of Tauri IPC. It covers what
		 * `shouldInterceptRequest` cannot see: playlists assembled in JavaScript,
		 * MediaSource wrappers and a `video` element pointed straight at a file.
		 *
		 * Injected on page start and again on page finish; the guard at the top
		 * keeps the second pass from double-hooking a page that is still there.
		 */
		val PROBE_SNIFFER = """
			(function () {
			  if (window.__neotvProbeSniffer) return;
			  window.__neotvProbeSniffer = 1;

			  function isMedia(value) {
			    try {
			      var path = String(value).split('#')[0].split('?')[0].toLowerCase();
			      return /\.m3u8$/.test(path) || /\.mp4$/.test(path);
			    } catch (err) { return false; }
			  }

			  function absolute(value) {
			    try { return new URL(String(value), location.href).href; }
			    catch (err) { return String(value); }
			  }

			  function report(value) {
			    if (!value) return;
			    var url = absolute(value);
			    // Same schemes the desktop sniffer refuses: the app's own IPC, a
			    // blank frame, and blobs, which are the player's own buffer and not
			    // something that can be fetched again.
			    if (/^(ipc|asset|tauri|about|data|blob):/i.test(url)) return;
			    if (!isMedia(url)) return;
			    try { if (window.NeoTVProbe) window.NeoTVProbe.report(url); } catch (err) {}
			  }

			  try {
			    var originalFetch = window.fetch;
			    if (originalFetch) {
			      window.fetch = function (input) {
			        try { report(input && input.url ? input.url : input); } catch (err) {}
			        return originalFetch.apply(this, arguments);
			      };
			    }
			  } catch (err) {}

			  try {
			    var originalOpen = XMLHttpRequest.prototype.open;
			    XMLHttpRequest.prototype.open = function (method, url) {
			      try { report(url); } catch (err) {}
			      return originalOpen.apply(this, arguments);
			    };
			  } catch (err) {}

			  try {
			    var mediaDescriptor = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'src');
			    if (mediaDescriptor && mediaDescriptor.set) {
			      Object.defineProperty(HTMLMediaElement.prototype, 'src', {
			        configurable: true,
			        get: mediaDescriptor.get,
			        set: function (value) {
			          try { report(value); } catch (err) {}
			          return mediaDescriptor.set.call(this, value);
			        }
			      });
			    }
			  } catch (err) {}

			  try {
			    var sourceDescriptor = Object.getOwnPropertyDescriptor(HTMLSourceElement.prototype, 'src');
			    if (sourceDescriptor && sourceDescriptor.set) {
			      Object.defineProperty(HTMLSourceElement.prototype, 'src', {
			        configurable: true,
			        get: sourceDescriptor.get,
			        set: function (value) {
			          try { report(value); } catch (err) {}
			          return sourceDescriptor.set.call(this, value);
			        }
			      });
			    }
			  } catch (err) {}

			  try {
			    var originalPlay = HTMLMediaElement.prototype.play;
			    if (originalPlay) {
			      HTMLMediaElement.prototype.play = function () {
			        try { report(this.currentSrc || this.src); } catch (err) {}
			        return originalPlay.apply(this, arguments);
			      };
			    }
			  } catch (err) {}

			  try {
			    document.addEventListener('loadstart', function (event) {
			      var target = event.target;
			      if (target && (target.currentSrc || target.src)) {
			        report(target.currentSrc || target.src);
			      }
			    }, true);
			  } catch (err) {}

			  // A playlist may have been requested before the hooks were in place,
			  // and resource timing still remembers it; the scan also catches a
			  // player that swaps `src` through a property path above.
			  setInterval(function () {
			    try {
			      if (window.performance && performance.getEntriesByType) {
			        var entries = performance.getEntriesByType('resource');
			        for (var i = 0; i < entries.length; i++) report(entries[i].name);
			      }
			      var nodes = document.querySelectorAll('video, source');
			      for (var j = 0; j < nodes.length; j++) {
			        report(nodes[j].currentSrc || nodes[j].src);
			      }
			    } catch (err) {}
			  }, 500);
			})();
		""".trimIndent()
	}
}
