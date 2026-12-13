package com.neotv.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat

/**
 * Keeps offline downloads alive while the app is in the background.
 *
 * A downloader lives in the app's own process: it walks the playlist, writes
 * the file and reports progress from Rust. Android is free to kill that process
 * the moment the activity is no longer visible unless something the system
 * recognises as user-visible work says otherwise — which is exactly what a
 * foreground service is. So while at least one download is running the page
 * raises this service over the `NeoTVAndroid` bridge, and lowers it when the
 * last one settles (or when the app comes back and finds nothing running).
 *
 * The notification is the price of the guarantee: one ongoing, low-importance
 * row that says what is happening and opens the app. Nothing else changes —
 * Rust still owns the queue, the progress, the OS progress bar and the
 * completion notification.
 */
class DownloadService : Service() {
	override fun onBind(intent: Intent?): IBinder? = null

	override fun onCreate() {
		super.onCreate()
		ensureChannel()
	}

	override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
		val label = intent?.getStringExtra(EXTRA_LABEL)?.takeIf { it.isNotBlank() }
			?: LABEL_RUNNING
		val notification = build(label)
		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
			startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
		} else {
			startForeground(NOTIFICATION_ID, notification)
		}
		/* Not sticky: if the process dies the downloads are gone with it, and a
		   restarted service would promise work that is not happening. */
		return START_NOT_STICKY
	}

	private fun build(label: String): Notification {
		val open = Intent(this, MainActivity::class.java).apply {
			flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
		}
		val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
			PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
		} else {
			PendingIntent.FLAG_UPDATE_CURRENT
		}
		val pending = PendingIntent.getActivity(this, 0, open, flags)

		return NotificationCompat.Builder(this, CHANNEL_ID)
			.setSmallIcon(applicationInfo.icon)
			.setContentTitle(CHANNEL_NAME)
			.setContentText(label)
			.setContentIntent(pending)
			.setOngoing(true)
			.setSilent(true)
			.setShowWhen(false)
			.setPriority(NotificationCompat.PRIORITY_LOW)
			.setCategory(NotificationCompat.CATEGORY_PROGRESS)
			.build()
	}

	private fun ensureChannel() {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
		val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
		if (manager.getNotificationChannel(CHANNEL_ID) != null) return
		val channel = NotificationChannel(
			CHANNEL_ID,
			CHANNEL_NAME,
			NotificationManager.IMPORTANCE_LOW,
		).apply {
			description = CHANNEL_DESCRIPTION
			setShowBadge(false)
			enableVibration(false)
		}
		manager.createNotificationChannel(channel)
	}

	companion object {
		private const val CHANNEL_ID = "neotv-downloads"
		/* The app ships in one language, so the notification text lives here
		   rather than in a resource the Android template does not carry. */
		private const val CHANNEL_NAME = "离线下载"
		private const val CHANNEL_DESCRIPTION = "下载影片时保持任务运行"
		private const val LABEL_RUNNING = "正在下载影片"
		private const val NOTIFICATION_ID = 0x0D0A

		/** Replaces the notification text; `stop()` hands the service back. */
		const val EXTRA_LABEL = "label"

		fun start(context: Context, label: String) {
			val intent = Intent(context, DownloadService::class.java)
				.putExtra(EXTRA_LABEL, label)
			if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
				context.startForegroundService(intent)
			} else {
				context.startService(intent)
			}
		}

		fun stop(context: Context) {
			context.stopService(Intent(context, DownloadService::class.java))
		}
	}
}
