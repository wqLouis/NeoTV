package com.neotv.app

import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.RoundedCorner
import android.webkit.JavascriptInterface
import android.webkit.MimeTypeMap
import android.webkit.WebView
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
		 * Raises or lowers the foreground service that keeps downloads running
		 * while the app is not on screen.
		 *
		 * The queue itself stays in Rust: the page only reports whether anything
		 * is running and what to say, and the host turns that into the promise
		 * Android needs (a visible, ongoing notification) or gives the service
		 * back. Called from the downloads store whenever a task starts, settles
		 * or is read from disk, so a stale service cannot outlive the work.
		 */
		@JavascriptInterface
		fun setDownloading(active: Boolean, label: String) {
			window.decorView.post {
				try {
					if (active) {
						DownloadService.start(
							this@MainActivity,
							label.ifBlank { "正在下载影片" },
						)
					} else {
						DownloadService.stop(this@MainActivity)
					}
				} catch (error: Throwable) {
					/* Android refuses a foreground service from the background; the
					   download keeps running in the app process either way, so this
					   is a lost guarantee, not a failed download. */
					Log.w(TAG, "download service could not change state: $error")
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

		/** What `ACTION_VIEW` needs to show a folder, in preference order. */
		val FOLDER_TYPES = arrayOf("resource/folder", "text/uri-list")
	}
}
