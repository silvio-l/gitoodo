package de.gitoodo.app.mobile

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * Keeps the app running while it is in the background, so the Rust side's watch
 * (src-mobile/src/watch.rs) can ask the desktop for new questions and notify (docs/mobile.md,
 * "Notifications"). It does no work itself; its quiet, permanent notification says that Gitoodo
 * is listening and opens the app. Not restarted after the system ends it: without the app there
 * is nothing to keep running.
 */
class WatchService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val manager = getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val channel = NotificationChannel(
        CHANNEL,
        getString(R.string.watch_channel),
        NotificationManager.IMPORTANCE_MIN,
      )
      channel.description = getString(R.string.watch_channel_hint)
      channel.setShowBadge(false)
      manager.createNotificationChannel(channel)
    }
    val open = PendingIntent.getActivity(
      this,
      0,
      Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val notification = NotificationCompat.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_gitoodo)
      .setContentTitle(getString(R.string.watch_title))
      .setContentText(getString(R.string.watch_text))
      .setContentIntent(open)
      .setOngoing(true)
      .setSilent(true)
      .setPriority(NotificationCompat.PRIORITY_MIN)
      .setCategory(NotificationCompat.CATEGORY_SERVICE)
      .build()
    val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
    } else {
      0
    }
    ServiceCompat.startForeground(this, ID, notification, type)
    return START_NOT_STICKY
  }

  private companion object {
    const val CHANNEL = "watch"
    const val ID = 4711
  }
}
