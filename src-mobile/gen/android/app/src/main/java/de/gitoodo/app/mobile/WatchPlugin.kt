package de.gitoodo.app.mobile

import android.annotation.SuppressLint
import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaPlayer
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject

/** The quiet counter notification of the app icon's badge (#2092): its channel and id. */
private const val BADGE_CHANNEL = "count"
private const val BADGE_ID = -4712

/** The count and words of the counter notification (src-mobile/src/badge.rs). */
@InvokeArg
class BadgeArgs {
  var count: Int = 0
  var channel: String = ""
  var channelHint: String = ""
  var title: String = ""
  var text: String = ""
}

/** The push half's key copy (src-mobile/src/push.rs, `pushKey`); `null` deletes it. */
@InvokeArg
class PushKeyArgs {
  var secret: String? = null
}

/** The notification plugin's intent extras of a tapped local notification. */
private const val LOCAL_ID = "NotificationId"
private const val LOCAL_ACTION = "NotificationUserAction"

/** Android 17's permission for connections into the local network (API 37). */
private const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
private const val ANDROID_17 = 37

/**
 * The Android side of the Rust app (src-mobile/src/notify.rs, docs/mobile.md):
 *
 * - `localNetwork` asks for Android 17's local-network permission before pairing; without it no
 *   connection reaches the paired computer. Older Android versions have no such permission.
 * - `start` and `stop` run [WatchService] while notifications are on, so new questions arrive
 *   as notifications with the app in the background.
 * - `badge` shows the number of waiting items as a quiet notification of its own that carries
 *   the number, from which launchers that show counts on the app icon take it; zero takes it
 *   away. Android has no badge without a notification (#2092).
 * - `pushToken`, `pushKey` and `takeOpen` are the push half (src-mobile/src/push.rs,
 *   [PushService]): the FCM token, the key copy that opens pushes, and the item a tapped push
 *   asked to open, once.
 * - `arrived` plays the chime and a short vibration for a new question while the app is in the
 *   front (#2113), as the ring mode allows: normal rings and vibrates, vibrate only vibrates,
 *   silent (and Do Not Disturb, which reports silent) does neither. While the app is in the front
 *   ([front]) a push stays quiet ([PushService]): the list sounds instead.
 *
 * Registered from Rust, not reachable from the page.
 */
@TauriPlugin(permissions = [Permission(strings = [LOCAL_NETWORK], alias = "localNetwork")])
class WatchPlugin(private val activity: Activity) : Plugin(activity) {
  companion object {
    /** The app is in the front: its list shows and sounds what is new (#2113). */
    @Volatile
    var front = false
  }

  override fun onResume(activity: AppCompatActivity) {
    front = true
  }

  override fun onPause(activity: AppCompatActivity) {
    front = false
  }

  @Command
  fun arrived(invoke: Invoke) {
    val context = activity.applicationContext
    val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    val mode = audio.ringerMode
    if (mode == AudioManager.RINGER_MODE_NORMAL) chime(context, audio)
    if (mode != AudioManager.RINGER_MODE_SILENT) vibrate(context)
    invoke.resolve()
  }

  /** The chime of the notifications, on the notification stream (its volume, its muting). */
  private fun chime(context: Context, audio: AudioManager) {
    try {
      val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_NOTIFICATION_EVENT)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()
      val player = MediaPlayer.create(context, R.raw.gitoodo_chime, attributes, audio.generateAudioSessionId())
        ?: return
      player.setOnCompletionListener { it.release() }
      player.start()
    } catch (err: Exception) {
      // No sound right now: the list marks what is new.
    }
  }

  private fun vibrate(context: Context) {
    val vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
      context.getSystemService(VibratorManager::class.java)?.defaultVibrator
    } else {
      @Suppress("DEPRECATION")
      context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
    } ?: return
    if (!vibrator.hasVibrator()) return
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        vibrator.vibrate(VibrationEffect.createOneShot(40, VibrationEffect.DEFAULT_AMPLITUDE))
      } else {
        @Suppress("DEPRECATION")
        vibrator.vibrate(40)
      }
    } catch (err: SecurityException) {
      // No vibration permission in this build: the chime says it.
    }
  }

  @Command
  fun localNetwork(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < ANDROID_17 || getPermissionState("localNetwork") == PermissionState.GRANTED) {
      answer(invoke, true)
      return
    }
    requestPermissionForAlias("localNetwork", invoke, "localNetworkAnswered")
  }

  @PermissionCallback
  private fun localNetworkAnswered(invoke: Invoke) {
    answer(invoke, getPermissionState("localNetwork") == PermissionState.GRANTED)
  }

  private fun answer(invoke: Invoke, granted: Boolean) {
    val result = JSObject()
    result.put("granted", granted)
    invoke.resolve(result)
  }

  @Command
  fun start(invoke: Invoke) {
    try {
      ContextCompat.startForegroundService(activity, Intent(activity, WatchService::class.java))
      invoke.resolve()
    } catch (err: Exception) {
      // Not allowed right now (the app went to the background first): the next start tries again.
      invoke.reject("watch: ${err.javaClass.simpleName}")
    }
  }

  @Command
  fun stop(invoke: Invoke) {
    activity.stopService(Intent(activity, WatchService::class.java))
    invoke.resolve()
  }

  /** The item of the push notification the app was opened or brought to the front with. */
  private var opened: JSObject? = null

  override fun load(webView: WebView) {
    remember(activity.intent)
  }

  override fun onNewIntent(intent: Intent) {
    remember(intent)
  }

  /** The id of the local notification the app was opened or brought to the front with. */
  private var openedId: Int? = null

  /**
   * A push carries its item in [EXTRA_OPEN]. A local notification of the notification plugin
   * carries only its id ([LOCAL_ID]); Rust knows its item (`Watch::notified`). The plugin's own
   * tap event reaches Rust without the notification on Android, so `take_open` asks here.
   */
  private fun remember(intent: Intent?) {
    if (intent == null) return
    val text = intent.getStringExtra(EXTRA_OPEN)
    if (text != null) {
      intent.removeExtra(EXTRA_OPEN)
      opened = try {
        val item = JSONObject(text)
        JSObject().put("account", item.getString("account"))
          .put("repo", item.getString("repo"))
          .put("number", item.getString("number"))
      } catch (err: Exception) {
        null
      }
      openedId = null
      return
    }
    if (intent.getStringExtra(LOCAL_ACTION) == "tap" && intent.hasExtra(LOCAL_ID)) {
      openedId = intent.getIntExtra(LOCAL_ID, 0)
      opened = null
    }
  }

  @Command
  fun takeOpen(invoke: Invoke) {
    val result = JSObject()
    result.put("target", opened ?: JSONObject.NULL)
    result.put("id", openedId ?: JSONObject.NULL)
    opened = null
    openedId = null
    invoke.resolve(result)
  }

  @Command
  fun pushToken(invoke: Invoke) {
    PushService.token(activity.applicationContext) { token ->
      val result = JSObject()
      result.put("token", token ?: JSONObject.NULL)
      invoke.resolve(result)
    }
  }

  @Command
  fun pushKey(invoke: Invoke) {
    val args = invoke.parseArgs(PushKeyArgs::class.java)
    try {
      PushKey.save(activity.applicationContext, args.secret)
      invoke.resolve()
    } catch (err: Exception) {
      invoke.reject("keystore: ${err.javaClass.simpleName}")
    }
  }

  override fun onDestroy(activity: AppCompatActivity) {
    if (activity.isFinishing) NotificationManagerCompat.from(activity).cancel(BADGE_ID)
  }

  @SuppressLint("MissingPermission") // checked: areNotificationsEnabled covers the permission
  @Command
  fun badge(invoke: Invoke) {
    val args = invoke.parseArgs(BadgeArgs::class.java)
    val manager = NotificationManagerCompat.from(activity)
    if (args.count <= 0 || !manager.areNotificationsEnabled()) {
      manager.cancel(BADGE_ID)
      invoke.resolve()
      return
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      // Low importance: in the notification list without sound, vibration or pop-up.
      val channel = NotificationChannel(BADGE_CHANNEL, args.channel, NotificationManager.IMPORTANCE_LOW)
      channel.description = args.channelHint
      channel.setShowBadge(true)
      channel.setSound(null, null)
      channel.enableVibration(false)
      activity.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }
    val open = PendingIntent.getActivity(
      activity,
      1,
      Intent(activity, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val notification = NotificationCompat.Builder(activity, BADGE_CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_gitoodo)
      .setContentTitle(args.title)
      .setContentText(args.text)
      .setContentIntent(open)
      .setNumber(args.count)
      .setBadgeIconType(NotificationCompat.BADGE_ICON_SMALL)
      .setSilent(true)
      .setOnlyAlertOnce(true)
      .setShowWhen(false)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setCategory(NotificationCompat.CATEGORY_STATUS)
      .build()
    try {
      manager.notify(BADGE_ID, notification)
    } catch (err: SecurityException) {
      // The permission went away in between: no badge, the app goes on.
    }
    invoke.resolve()
  }
}
