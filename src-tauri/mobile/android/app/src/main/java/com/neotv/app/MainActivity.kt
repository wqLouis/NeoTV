package com.neotv.app

import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.view.RoundedCorner
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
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
 */
class MainActivity : TauriActivity() {
	private var webView: WebView? = null
	private var immersive = false
	private var dark = true
	private var published: String? = null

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

	/** WebView bridges are called off the UI thread, so everything posts back. */
	inner class Bridge {
		@JavascriptInterface
		fun insets(): String = insetsJson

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
	}

	private companion object {
		const val ZERO_INSETS =
			"""{"top":0,"right":0,"bottom":0,"left":0,"gestureBottom":0,"gestureSide":0,"cornerRadius":0}"""
	}
}
