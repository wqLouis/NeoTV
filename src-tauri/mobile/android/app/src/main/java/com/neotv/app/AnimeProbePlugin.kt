package com.neotv.app

import android.app.Activity
import android.util.Log
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

/**
 * `start` payload: everything the host needs to run one probe.
 *
 * `scripts` are Rust's, not ours: the sniffer lives in
 * `src-tauri/src/mods/anime/probe_mobile.rs` alongside the desktop one, and this
 * side never inspects or composes them.
 */
@InvokeArg
internal class ProbeStartArgs {
	var token: String = ""
	var url: String = ""
	var userAgent: String = ""
	var referer: String = ""
	var scripts: List<String> = emptyList()
	var timeoutMs: Long = 0
	/** Where observations go; see `probe_mobile.rs`. */
	var channel: Channel? = null
}

/** `loadFrame` payload: the second attempt, decided by Rust. */
@InvokeArg
internal class ProbeLoadFrameArgs {
	var token: String = ""
	var url: String = ""
}

/** `stop` payload. */
@InvokeArg
internal class ProbeStopArgs {
	var token: String = ""
}

/**
 * The Rust-facing half of the Android media probe.
 *
 * The Rust backend calls these commands through
 * `PluginHandle::run_mobile_plugin_async` and receives every observation on the
 * `Channel` it passes to [start]; that is the mobile streaming path Tauri
 * documents (`sendChannelData` on this side, `register_channel` on the other),
 * and it avoids a JS round trip for a probe the web UI is not driving.
 *
 * The split is deliberate: Rust owns the scripts, the URL policy, the ad
 * blocklist and the 25 s budget, so Android and desktop resolve an episode with
 * exactly the same rules. [AnimeProbeHost] only runs the headless WebView and
 * forwards what it sees.
 */
@TauriPlugin
class AnimeProbePlugin(private val activity: Activity) : Plugin(activity) {
	private var host: AnimeProbeHost? = null

	/**
	 * Starts one probe and resolves as soon as the page is loading; the outcome
	 * arrives later on the channel.
	 */
	@Command
	fun start(invoke: Invoke) {
		val args = try {
			invoke.parseArgs(ProbeStartArgs::class.java)
		} catch (error: Exception) {
			invoke.reject("无法解析探测参数", error)
			return
		}
		val channel = args.channel
		if (channel == null) {
			invoke.reject("探测通道缺失")
			return
		}
		if (args.token.isBlank() || args.url.isBlank()) {
			invoke.reject("剧集地址无效")
			return
		}

		activity.runOnUiThread {
			val host = host()
			val error = host.start(
				args.token,
				args.url,
				args.userAgent,
				args.referer,
				args.scripts,
				channel
			)
			if (error == null) invoke.resolve() else invoke.reject(error)
		}
	}

	/** Blanks the probe page; the WebView itself stays warm for the next episode. */
	@Command
	fun stop(invoke: Invoke) {
		val args = try {
			invoke.parseArgs(ProbeStopArgs::class.java)
		} catch (error: Exception) {
			invoke.reject("无法解析探测参数", error)
			return
		}
		activity.runOnUiThread {
			host?.stop(args.token)
			invoke.resolve()
		}
	}

	/** Loads one frame URL as a document of its own. */
	@Command
	fun loadFrame(invoke: Invoke) {
		val args = try {
			invoke.parseArgs(ProbeLoadFrameArgs::class.java)
		} catch (error: Exception) {
			invoke.reject("无法解析探测参数", error)
			return
		}
		activity.runOnUiThread {
			host?.loadFrame(args.token, args.url)
			invoke.resolve()
		}
	}

	/**
	 * The activity is going away: the only path that destroys the WebView, since
	 * everything else reuses it.
	 */
	override fun onDestroy(activity: AppCompatActivity) {
		super.onDestroy(activity)
		val current = host ?: return
		host = null
		// This runs from the activity's own `onDestroy`, on the UI thread.
		current.destroy()
		Log.d(TAG, "android probe host destroyed with the activity")
	}

	private fun host(): AnimeProbeHost {
		host?.let { return it }
		val created = AnimeProbeHost(activity)
		host = created
		return created
	}

	private companion object {
		const val TAG = "NeoTV"
	}
}
